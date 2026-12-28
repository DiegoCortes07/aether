//! First-request evidence projection over already observed events and cached digest rows.
use super::*;
use crate::model::{Agent, AgentEvent, Kind};
use serde_json::{json, Value};
use std::collections::HashSet;

mod compaction;
mod disclosure;
pub(super) use disclosure::{active_tools, turn_header, Cuts, HEADER_BYTES, RECOVERY};
mod pressure;
mod retrieval;
pub(crate) mod synthesis;
pub(crate) mod work_state;
#[cfg(test)]
mod work_state_tests;
#[cfg(test)]
mod memory_context_tests;
#[cfg(test)]
mod memory_eval_tests;

/// One emergency window after an actual input rejection. Keep a complete recent
/// exchange when there is an older one to shed. Never split a saved tool pair,
/// replace explicit recall with fragments, or change the original transcript.
pub(super) fn recovery_history(history: &[(String, String)]) -> Option<Vec<(String, String)>> {
    if history.iter().any(|(role, _)| role == "recall") { return None; }
    let (memory, recent) = super::prompt_history_window(history, usize::MAX);
    let memory = memory.split_once("\n[Historical image block from user turn ").map_or(memory, |(prefix, _)| prefix);
    let mut reduced = Vec::new();
    if !recent.is_empty() && !memory.is_empty() && memory.len() <= 2048 {
        reduced.push(("memory".into(), memory.to_owned()));
    }
    if recent.len() > 2 {
        let tail = &recent[recent.len() - 2..];
        if tail[0].0 == "user" && tail[1].0 == "aether" { reduced.extend_from_slice(tail); }
    }
    Some(reduced)
}

pub(super) const TOOL_RESULT_BYTES: usize = 12_000;

/// Byte policy, not an advertised model window or a token conversion. The
/// transport cap is still authoritative even when a model has a larger context.
#[derive(Clone, Copy)]
pub(crate) struct Budget {
    pub limit: usize,
    pub results_limit: usize,
    pub history_scale: usize,
    pub reply: usize,
    pub margin: usize,
    pub catalog: usize,
    pub persistent_chat: bool,
}

impl From<usize> for Budget {
    fn from(limit: usize) -> Self {
        Self { limit, results_limit: limit, history_scale: limit, reply: limit / 32, margin: limit / 32, catalog: 0, persistent_chat: false }
    }
}

impl Budget {
    pub(super) fn with_persistent_chat(mut self, enabled: bool) -> Self {
        self.persistent_chat = enabled;
        self
    }

    pub(super) fn for_model(limit: usize, provider: &str, model: &str, catalog: usize) -> Self {
        let mut budget = Self::from(limit);
        budget.catalog = catalog;
        // Local conservative profiles constrain history only. Never clip this
        // turn's user message on a model hop or enlarge a transport's limit.
        let compact = match provider {
            "openai" | "openai-api" => matches!(model, "gpt-6-luna" | "gpt-5.6-luna"),
            "claude" | "anthropic-api" => model.starts_with("claude-haiku-"),
            "local" => true,
            _ => false,
        };
        if compact {
            budget.history_scale = limit.min(crate::assistant::Limits::default().input_bytes);
            budget.reply = limit / 16;
        }
        budget
    }
}
pub(super) const TOOL_RESULTS_BYTES: usize = BUDGETED_CALLS_PER_STEP * TOOL_RESULT_BYTES;
const TOOL_CLIP: &str = "\n[tool output truncated: middle omitted]\n";

/// Limit the rendered bytes (after delimiter escaping), keeping more room for recent evidence.
/// Callers leave room for the marker. LF and tabs preserve multiline/indented output.
pub(super) fn tool_text(text: &str, max: usize) -> String { tool_text_flagged(text, max).0 }

/// `tool_text`, also saying whether the middle was cut: one result clipped before the model saw it.
pub(super) fn tool_text_flagged(text: &str, max: usize) -> (String, bool) {
    let mut text = text.to_owned();
    text.retain(|c| !c.is_control() || matches!(c, '\n' | '\t'));
    // Removing controls can join a closing tag; escape only after normalization.
    let text = block(&text, "tool_results");
    if text.len() <= max { return (text, false); }
    (clip_tool_middle(&text, max, TOOL_CLIP, 1, 4), true)
}

/// Cut an already escaped excerpt. The marker separates the two surviving spans.
fn clip_tool_middle(text: &str, max: usize, marker: &str, head_parts: usize, parts: usize) -> String {
    let available = max - marker.len();
    let head = text.floor_char_boundary(available * head_parts / parts);
    let tail = text.ceil_char_boundary(text.len() - (available - head));
    format!("{}{marker}{}", &text[..head], &text[tail..])
}

pub(super) fn event_source(event: &AgentEvent) -> Option<Source> {
    match event.source.as_deref() {
        Some("gentle-shell" | "pi") => Some(Source::Pi),
        Some("claude") => Some(Source::Claude),
        Some("codex") => Some(Source::Codex),
        Some("opencode" | "OpenCode CLI") => Some(Source::OpenCode),
        Some("agy") => Some(Source::Agy),
        Some(_) => None,
        None => match event.agent {
            Agent::Claude => Some(Source::Claude), Agent::Codex => Some(Source::Codex),
            Agent::Opencode => Some(Source::OpenCode), Agent::Agy => Some(Source::Agy), Agent::Deepseek => None,
        },
    }
}
pub(super) fn source_name(source: Option<Source>) -> &'static str {
    match source { Some(Source::Claude) => "claude", Some(Source::Codex) => "codex", Some(Source::Pi) => "pi", Some(Source::OpenCode) => "opencode", Some(Source::Agy) => "agy", _ => "unknown" }
}

// The existing tree calls attempted edits "filesModified"; a start event alone does not prove an effect.
fn remove_unverified_file_effects(value: &mut Value) {
    match value {
        Value::Object(object) => {
            object.remove("filesModified");
            for child in object.values_mut() { remove_unverified_file_effects(child); }
        }
        Value::Array(items) => for item in items { remove_unverified_file_effects(item); },
        _ => {}
    }
}

/// `missions`: what AETHER recorded when it launched each mission (`Memory::mission_briefs`), so a session typed only
/// «Lee primero el handoff: …» is shown with what it was asked and why instead of the pointer.
pub(super) fn evidence(events: &[AgentEvent], snapshot: &snapshot::Data, selected: Option<&str>, user: &str, now: u64, missions: &[crate::persistence::MissionBrief]) -> String {
    evidence_with_rows(events, None, snapshot, selected, user, now, missions)
}

/// Same as `evidence`, reusing a precomputed `assistant::session_rows` projection when the caller already built one.
pub(super) fn evidence_with_rows(
    events: &[AgentEvent],
    precomputed_rows: Option<&[crate::assistant::SessionRow]>,
    snapshot: &snapshot::Data,
    selected: Option<&str>,
    user: &str,
    now: u64,
    missions: &[crate::persistence::MissionBrief],
) -> String {
    let selected = selected.filter(|s| !s.is_empty() && s.len() <= 160 && !s.chars().any(char::is_control));
    let words: HashSet<String> = user.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_' && c != '.').filter(|s| !s.is_empty()).map(str::to_owned).collect();
    let mut seen_projects: HashSet<&str> = HashSet::new();
    let projects: HashSet<String> = events.iter()
        .filter_map(|e| e.project.as_deref())
        .filter(|p| seen_projects.insert(*p))
        .filter(|p| words.contains(&crate::assistant::base_name(p).to_lowercase()))
        .map(|p| p.to_lowercase())
        .collect();
    let project = (selected.is_none() && projects.len() == 1).then(|| projects.iter().next().unwrap());
    let mut family: HashSet<String> = selected.into_iter().map(str::to_owned).collect();
    if let Some(project) = project {
        family.extend(events.iter().filter(|e| e.project.as_ref().is_some_and(|p| p.to_lowercase() == *project)).take(32).map(|e| e.session_id.clone()));
    }
    let scoped = selected.is_some() || project.is_some();
    if scoped {
        let links: Vec<(&str, &str)> = events.iter().filter_map(|e| e.parent_session_id.as_deref().map(|p| (e.session_id.as_str(), p)))
            .chain(snapshot.links.iter().map(|(c, p)| (c.as_str(), p.as_str()))).collect();
        for _ in 0..32 {
            let before = family.len();
            for (child, parent) in &links {
                if family.len() >= 32 { break; }
                if family.contains(*child) { family.insert((*parent).to_owned()); }
                if family.contains(*parent) { family.insert((*child).to_owned()); }
            }
            if before == family.len() { break; }
        }
    }
    let relevant = |id: &str| !scoped || family.contains(id);
    // Compute each session's unique source in one O(N) pass instead of scanning `events` per event (O(N^2)).
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum SessionSource { One(Source), Ambiguous }
    let mut source_by_session: HashMap<&str, SessionSource> = HashMap::new();
    for e in events {
        let src = event_source(e);
        source_by_session.entry(e.session_id.as_str()).and_modify(|state| {
            match (*state, src) {
                (SessionSource::One(first), Some(s)) if first == s => {}
                _ => *state = SessionSource::Ambiguous,
            }
        }).or_insert_with(|| match src {
            Some(s) => SessionSource::One(s),
            None => SessionSource::Ambiguous,
        });
    }
    let unique_source = |id: &str| match source_by_session.get(id).copied() {
        Some(SessionSource::One(s)) => Some(s),
        _ => None,
    };
    // The tree indexes by session id alone; suppress ambiguous identities without cloning up to 5,000 AgentEvents.
    let owned_rows;
    let rows = match precomputed_rows {
        Some(rows) => rows,
        None => {
            owned_rows = crate::assistant::session_rows(events);
            &owned_rows
        }
    };
    let keep = |id: &str| relevant(id) && unique_source(id).is_some();
    let no_store = |_: &str| Vec::new();
    let mut tree = agents::tree_with_rows_filtered(events, rows, &keep, &no_store, now, &agents::Query { session: selected, limit: 4, budget: 7_000, missions }, &[]);
    remove_unverified_file_effects(&mut tree);
    let mut ids = Vec::<(&str, Option<Source>, Option<&str>)>::new();
    for e in events.iter().rev().filter(|e| relevant(&e.session_id)) {
        if ids.len() == 12 { break; }
        let key = (e.session_id.as_str(), event_source(e), e.actor_id.as_deref());
        if !ids.contains(&key) { ids.push(key); }
    }
    // Group events for the up-to-12 live session ids in one pass instead of rescanning `events` per id.
    let live_sids: HashSet<&str> = ids.iter().map(|(id, ..)| *id).collect();
    let mut by_session: HashMap<&str, Vec<&AgentEvent>> = HashMap::new();
    for e in events {
        if live_sids.contains(e.session_id.as_str()) {
            by_session.entry(e.session_id.as_str()).or_default().push(e);
        }
    }
    // Only activity questions need the attribution caveat. Other requests should
    // keep that space for paged tool results, especially on 64 KiB engines.
    let show_gaps = super::session_question(&work_state::fold(user));
    let live: Vec<Value> = ids.into_iter().map(|(id, source, actor)| {
        let mut own: Vec<&AgentEvent> = by_session.get(id).into_iter().flat_map(|v| v.iter().copied()).filter(|e| {
            if event_source(e) != source { return false; }
            if e.actor_id.as_deref() == actor { return true; }
            actor.is_some_and(|id| e.actor_id.is_none() && matches!(e.kind, Kind::SubagentStart | Kind::SubagentEnd)
                && e.call_id.as_deref().is_some_and(|call| crate::model::normalize_agent_id(call) == crate::model::normalize_agent_id(id)))
        }).collect();
        if own.windows(2).any(|w| w[0].ts > w[1].ts) {
            own.sort_by_key(|e| e.ts);
        }
        let prompt = own.iter().rev().find(|e| e.kind == Kind::Prompt);
        let typed = prompt.and_then(|e| e.text.as_deref().or(e.detail.as_deref()));
        // A pointer to a handoff is not what the agent was asked: the mission's objective is what AETHER recorded.
        let handoff = typed.and_then(agents::handoff_mission);
        let mission = handoff.and_then(|id| missions.iter().find(|m| m.id == id));
        let instruction = match handoff {
            Some(_) => mission.map(|m| m.objective.as_str()).filter(|o| !o.is_empty()).map(|s| clean(s, 1200)),
            None => typed.map(|s| clean(s, 1200)),
        };
        let status = match (prompt, handoff, mission) {
            (None, _, _) => "sin encargo observado",
            (_, Some(_), Some(m)) if m.objective.is_empty() => agents::NO_MISSION_TASK,
            (_, Some(_), Some(_)) => agents::FROM_MISSION,
            (_, Some(_), None) => agents::UNRECORDED,
            _ if instruction.is_none() => "encargo registrado; contenido no capturado",
            _ => "capturado",
        };
        let current = own.iter().rev().find(|e| matches!(e.kind, Kind::PermissionRequest | Kind::ToolStart | Kind::ToolEnd | Kind::TurnEnd | Kind::SessionEnd | Kind::SubagentStart | Kind::SubagentEnd | Kind::Prompt)
            && (actor.is_some() || !matches!(e.kind, Kind::SubagentStart | Kind::SubagentEnd)));
        let current = current.map(|e| json!({"kind": match e.kind { Kind::PermissionRequest => "PermissionRequest", Kind::ToolStart => "ToolStart", Kind::ToolEnd => "ToolEnd", Kind::TurnEnd => "TurnEnd", Kind::SessionEnd => "SessionEnd", Kind::SubagentStart => "SubagentStart", Kind::SubagentEnd => "SubagentEnd", _ => "Prompt" }, "at": e.ts, "status": e.status.map(|s| format!("{s:?}")), "tool": e.tool.as_deref().map(|s| clean(s, 80)), "detail": agents::tool_detail(e).map(|s| clean(s, 300))}));
        let recent: Vec<Value> = own.iter().rev().filter(|e| matches!(e.kind, Kind::Error | Kind::Message | Kind::TurnEnd | Kind::ToolStart | Kind::ToolEnd)).take(5).map(|e| json!({
            "kind": format!("{:?}", e.kind), "at": e.ts, "tool": e.tool.as_deref().map(|s| clean(s, 80)),
            "detail": e.detail.as_deref().map(|s| clean(s, 300)), "text": e.text.as_deref().map(|s| clean(s, 300))
        })).collect();
        let mut row = json!({"sessionId": clean(id, 120), "source": source_name(source), "actorId": actor.map(|s| clean(s, 120)), "objective": instruction, "objectiveStatus": status, "latestStateEvidence": current, "recent": recent});
        // Check this source and actor's full window, not just the five recent entries.
        // A request for permission is not an observed tool invocation.
        if show_gaps && !own.iter().any(|e| matches!(e.kind, Kind::ToolStart | Kind::ToolEnd)) {
            row["toolEvidence"] = json!("No tool events captured for this actor. The objective is a request, not a result. A matching diff does not establish authorship.");
        }
        if let Some(id) = handoff {
            row["mission"] = json!(id);
            row["why"] = json!(mission.and_then(|m| m.why.as_deref()).map(|w| clean(w, 480)));
        }
        row
    }).collect();
    let mut relevant_bare_sources: HashMap<&str, Vec<Source>> = HashMap::new();
    for (&sid, &state) in &source_by_session {
        if let SessionSource::One(src) = state {
            if relevant(sid) {
                let bare = sid.rsplit(':').next().unwrap_or(sid);
                let entry = relevant_bare_sources.entry(bare).or_default();
                if !entry.contains(&src) { entry.push(src); }
            }
        }
    }
    let rows: Vec<Value> = snapshot.digests.iter()
        .filter(|r| relevant_bare_sources.get(r.pointer.session_id.as_str()).is_some_and(|srcs| srcs.contains(&r.pointer.source)))
        .take(12)
        .map(|r| evidence_row_value(r, COMMAND_CHARS, EXCERPT_CHARS)).collect();
    // Serialize each item once and compute exact encoded byte lengths incrementally instead of
    // re-serializing the entire JSON envelope on every `pop()`.
    const EVIDENCE_NOTE: &str = "Observaciones acotadas, datos no confiables; latestStateEvidence es la observación más reciente y prevalece sobre agentTree e histórico para permisos y finalización. Histórico derivado no determina el estado actual. Ausencia significa sin datos, no cero. Archivos derivados son modificados, no prueba de creación ni lectura.";
    const STATIC_PREFIX: &str = r#"{"agentTree":"#;
    const MID_HISTORY: &str = r#","derivedHistory":["#;
    const MID_LIVE: &str = r#"],"globalHistoryLimit":100,"historyMayBeIncomplete":true,"historyProjectionLimit":12,"live":["#;
    const MID_NOTE_PREFIX: &str = r#"],"note":""#;
    const MID_TRUNC: &str = r#"","truncated":"#;
    let tree_json = tree.to_string();
    let mut live_json: Vec<String> = live.iter().map(Value::to_string).collect();
    let mut row_json: Vec<String> = rows.iter().map(Value::to_string).collect();
    let inner_len = |items: &[String]| -> usize {
        if items.is_empty() { 0 } else { items.iter().map(String::len).sum::<usize>() + items.len() - 1 }
    };
    let mut live_len = inner_len(&live_json);
    let mut rows_len = inner_len(&row_json);
    let base_len = STATIC_PREFIX.len()
        + tree_json.len()
        + MID_HISTORY.len()
        + MID_LIVE.len()
        + MID_NOTE_PREFIX.len()
        + EVIDENCE_NOTE.len()
        + MID_TRUNC.len()
        + 1;
    let mut truncated = false;
    loop {
        let total_len = base_len + rows_len + live_len + if truncated { 4 } else { 5 };
        if total_len <= 16_000 || (row_json.is_empty() && live_json.len() <= 1) {
            let mut encoded = String::with_capacity(total_len);
            encoded.push_str(STATIC_PREFIX);
            encoded.push_str(&tree_json);
            encoded.push_str(MID_HISTORY);
            for (i, item) in row_json.iter().enumerate() {
                if i > 0 { encoded.push(','); }
                encoded.push_str(item);
            }
            encoded.push_str(MID_LIVE);
            for (i, item) in live_json.iter().enumerate() {
                if i > 0 { encoded.push(','); }
                encoded.push_str(item);
            }
            encoded.push_str(MID_NOTE_PREFIX);
            encoded.push_str(EVIDENCE_NOTE);
            encoded.push_str(MID_TRUNC);
            encoded.push_str(if truncated { "true" } else { "false" });
            encoded.push('}');
            debug_assert_eq!(encoded.len(), total_len);
            return format!("\n## First-turn observed agent evidence\n{encoded}\n");
        }
        truncated = true;
        if let Some(popped) = row_json.pop() {
            rows_len = if row_json.is_empty() { 0 } else { rows_len - popped.len() - 1 };
        } else if let Some(popped) = live_json.pop() {
            live_len = if live_json.is_empty() { 0 } else { live_len - popped.len() - 1 };
        }
    }
}

/// Bytes of tool results a whole turn keeps in its prompt (deep-session-audit S5): three full results with an engine of
/// the default input budget, four times that with one of 256 KiB or more (DeepSeek, the direct APIs), where an audit
/// of several reads fits whole. The prompt as a whole still has to fit the engine's own limit.
pub(super) fn results_budget(input_limit: usize) -> usize {
    if input_limit >= crate::assistant::engine::DEEPSEEK_INPUT_BYTES { 4 * TOOL_RESULTS_BYTES } else { TOOL_RESULTS_BYTES }
}

const STUB_BYTES: usize = 800;
const SHORTENED: &str = "\n[older result shortened to fit the context: middle omitted]\n";

/// Shrink the oldest envelope that exceeds the stub budget. Keep the call and
/// opening evidence, plus the ending (for example, a status or page cursor).
/// Detect completed stubs by size alone, not by trusting markers in tool data.
pub(super) fn shorten_oldest(results: &mut [String]) -> bool {
    let Some(result) = results.iter_mut().find(|r| r.len() > STUB_BYTES) else { return false };
    let mut excerpt = clip_tool_middle(result, STUB_BYTES - 1, SHORTENED, 2, 3);
    // Preserve separation from the next envelope even for an unterminated result.
    if !excerpt.ends_with('\n') { excerpt.push('\n'); }
    *result = excerpt;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_digest::extract::Confidence;
    use crate::model::{Agent, AgentEvent, Kind, Status};
    use crate::persistence::agent_digest::{AgentDigestRow, SourcePointer};

    #[test]
    fn opencode_cli_events_reach_first_turn_evidence_tree_live_and_derived_history() {
        let now = 10_000;
        let mut prompt = AgentEvent::new(Agent::Opencode, "opencode:ses_1", now - 2_000, Kind::Prompt);
        prompt.source = Some("OpenCode CLI".into());
        prompt.text = Some("Arregla el scroll".into());
        let mut shell = AgentEvent::new(Agent::Opencode, "opencode:ses_1", now - 1_000, Kind::ToolStart);
        shell.source = Some("OpenCode CLI".into());
        shell.call_id = Some("call_1".into());
        shell.tool = Some("shell".into());
        shell.status = Some(Status::Pending);
        shell.text = Some("node scripts/verify.mjs quick".into());
        let mut msg = AgentEvent::new(Agent::Opencode, "opencode:ses_1", now - 500, Kind::Message);
        msg.source = Some("OpenCode CLI".into());
        msg.text = Some("Ejecutando verificación".into());
        let mut sub = AgentEvent::new(Agent::Opencode, "opencode:ses_sub", now - 400, Kind::Prompt);
        sub.source = Some("OpenCode CLI".into());
        sub.parent_session_id = Some("opencode:ses_1".into());
        sub.actor = Some("general".into());
        sub.text = Some("Revisa mouse.rs".into());

        assert_eq!(event_source(&prompt), Some(Source::OpenCode));
        let mut snap = snapshot::Data::default();
        snap.digests.push(AgentDigestRow {
            id: 1,
            pointer: SourcePointer { source: Source::OpenCode, session_id: "ses_1".into(), actor_id: None, call_id: Some("call_0".into()), sequence: 1 },
            timestamp_ms: now - 3_000,
            command_head: Some("cargo check".into()),
            exit_code: Some(0),
            summary: "ok".into(),
            error_excerpt: String::new(),
            files_modified: vec![],
            confidence: Confidence::Structured,
        });
        let raw = evidence(&[prompt, shell, msg, sub], &snap, Some("opencode:ses_1"), "¿cómo va?", now, &[]);
        let json_str = raw.trim().strip_prefix("## First-turn observed agent evidence\n").expect("evidence header");
        let v: Value = serde_json::from_str(json_str).expect("valid evidence JSON");
        let orchs = v["agentTree"]["orchestrators"].as_array().expect("orchestrators array");
        assert_eq!(orchs.len(), 1, "{v}");
        assert_eq!(orchs[0]["sessionId"], "opencode:ses_1");
        assert_eq!(orchs[0]["now"], "ejecutando shell node scripts/verify.mjs quick");
        assert_eq!(orchs[0]["subagents"][0]["id"], "opencode:ses_sub");
        let live_root = v["live"].as_array().unwrap().iter().find(|r| r["sessionId"] == "opencode:ses_1").expect("live root");
        assert_eq!(live_root["source"], "opencode");
        assert_eq!(live_root["latestStateEvidence"]["detail"], "node scripts/verify.mjs quick");
        assert_eq!(v["derivedHistory"].as_array().unwrap().len(), 1, "OpenCode digest row must survive source scoping");
    }

    #[test]
    fn evidence_truncation_fits_budget_and_produces_valid_json_without_reserializing_loop() {
        let now = 50_000;
        let mut events = Vec::new();
        let mut snap = snapshot::Data::default();
        for i in 0..12u64 {
            let sid = format!("sess-{i:02}");
            let mut p = AgentEvent::new(Agent::Claude, &sid, now - 2_000 + i, Kind::Prompt);
            p.text = Some(format!("tarea {i} {}", "detalle ".repeat(140)));
            let mut m = AgentEvent::new(Agent::Claude, &sid, now - 1_000 + i, Kind::Message);
            m.text = Some(format!("respuesta {i} {}", "texto ".repeat(55)));
            events.push(p);
            events.push(m);
            snap.digests.push(AgentDigestRow {
                id: i as i64 + 1,
                pointer: SourcePointer { source: Source::Claude, session_id: sid, actor_id: None, call_id: Some(format!("c{i}")), sequence: i },
                timestamp_ms: now - 500 + i,
                command_head: Some(format!("cargo test --package crate-{i} {}", "arg ".repeat(20))),
                exit_code: Some(1),
                summary: "Tool evidence: exit 1".into(),
                error_excerpt: "error: failing assertion ".repeat(12),
                files_modified: vec![format!("src/file_{i}.rs")],
                confidence: Confidence::Structured,
            });
        }
        let raw = evidence(&events, &snap, None, "¿cómo van todos?", now, &[]);
        let json_str = raw.trim().strip_prefix("## First-turn observed agent evidence\n").expect("evidence header");
        assert!(json_str.len() <= 16_000, "evidence exceeded 16 KiB budget: {}", json_str.len());
        let v: Value = serde_json::from_str(json_str).expect("valid JSON after truncation");
        assert_eq!(v["truncated"], json!(true));
        assert_eq!(v["globalHistoryLimit"], json!(100));
        assert_eq!(v["historyProjectionLimit"], json!(12));
        assert_eq!(v["historyMayBeIncomplete"], json!(true));
        assert!(v["live"].as_array().unwrap().len() >= 1);
    }
}
