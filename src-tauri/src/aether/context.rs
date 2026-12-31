//! First-request evidence projection over already observed events and cached digest rows.
use super::*;
use crate::model::{Agent, AgentEvent, Kind};
use serde_json::{json, Value};
use std::collections::HashSet;

mod compaction;
mod disclosure;
pub(super) use disclosure::{turn_header, Cuts, ToolList, HEADER_BYTES, RECOVERY};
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
    pub has_purpose_index: bool,
}

impl From<usize> for Budget {
    fn from(limit: usize) -> Self {
        Self {
            limit,
            results_limit: limit,
            history_scale: limit,
            reply: limit / 32,
            margin: limit / 32,
            catalog: 0,
            persistent_chat: false,
            has_purpose_index: false,
        }
    }
}

impl Budget {
    pub(super) fn with_persistent_chat(mut self, enabled: bool) -> Self {
        self.persistent_chat = enabled;
        self
    }

    pub(super) fn with_purpose_index(mut self, enabled: bool) -> Self {
        self.has_purpose_index = enabled;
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

const EVIDENCE_MAX_BYTES: usize = 5_000;
const LIVE_PROJECTION_LIMIT: usize = 12;
const HISTORY_PROJECTION_LIMIT: usize = 12;

/// `missions`: what AETHER recorded when it launched each mission (`Memory::mission_briefs`), so a session typed only
/// «Lee primero el handoff: …» is shown with what it was asked and why instead of the pointer.
pub(super) fn evidence(events: &[AgentEvent], snapshot: &snapshot::Data, selected: Option<&str>, user: &str, now: u64, missions: &[crate::persistence::MissionBrief]) -> String {
    let rows = crate::assistant::session_rows(events);
    let scope = ambient::Ambient::for_turn(user, selected, None, None, None, &rows, snapshot, now);
    evidence_with_rows(events, &rows, snapshot, selected, user, now, missions, &scope)
}

/// The text tree (`world::session_tree`) and structured evidence share the same `Ambient` projection;
/// `evidence_with_rows` carries live state and derived history without duplicating `agentTree`.
#[allow(clippy::too_many_arguments)]
pub(super) fn evidence_with_rows(
    events: &[AgentEvent],
    rows: &[crate::assistant::SessionRow],
    snapshot: &snapshot::Data,
    _selected: Option<&str>,
    user: &str,
    now: u64,
    missions: &[crate::persistence::MissionBrief],
    scope: &ambient::Ambient,
) -> String {
    if !scope.has_detail() { return String::new(); }
    let relevant = |id: &str| scope.includes(id);
    // Compute each session's unique source and bucket relevant events in a single O(N) pass.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum SessionSource { One(Source), Ambiguous }
    let mut source_by_session: HashMap<&str, SessionSource> = HashMap::new();
    let mut by_session: HashMap<&str, Vec<&AgentEvent>> = HashMap::new();
    for e in events {
        let src = event_source(e);
        let sid = e.session_id.as_str();
        source_by_session.entry(sid).and_modify(|state| {
            match (*state, src) {
                (SessionSource::One(first), Some(s)) if first == s => {}
                _ => *state = SessionSource::Ambiguous,
            }
        }).or_insert_with(|| match src {
            Some(s) => SessionSource::One(s),
            None => SessionSource::Ambiguous,
        });
        if relevant(sid) {
            by_session.entry(sid).or_default().push(e);
        }
    }
    let mut seen_live = HashSet::<(&str, &'static str, Option<&str>)>::new();
    let mut ids = Vec::<(&str, Option<Source>, Option<&str>)>::new();
    // On the fleet desk retain current permission waits through both row and byte trimming.
    // The session projection owns liveness; the request identifies the source and actor.
    let mut waiting = HashSet::new();
    if scope.overview() {
        waiting.extend(rows.iter().filter(|r| r.state == "waiting-permission" && r.live_at(now)).map(|r| r.id.as_str()));
    }
    let mut pinned = 0;
    for e in events.iter().rev().filter(|e| relevant(&e.session_id)) {
        let src = event_source(e);
        let id = (e.session_id.as_str(), src, e.actor_id.as_deref());
        let first = seen_live.insert((id.0, source_name(src), id.2));
        if e.kind == Kind::PermissionRequest && pinned < LIVE_PROJECTION_LIMIT && waiting.remove(id.0) {
            // Later transcript text can already have placed this actor in the ordinary slice.
            if !first { ids.retain(|v| *v != id); }
            ids.insert(pinned, id);
            ids.truncate(LIVE_PROJECTION_LIMIT);
            pinned += 1;
        } else if first && ids.len() < LIVE_PROJECTION_LIMIT {
            ids.push(id);
        }
    }
    let mut omitted_live = seen_live.len() - ids.len();
    let model_by_session: HashMap<&str, &str> = rows
        .iter()
        .filter_map(|r| r.model.as_deref().map(|m| (r.id.as_str(), m)))
        .collect();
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
            Some(_) => mission.map(|m| m.objective.as_str()).filter(|o| !o.is_empty()).map(|s| clean(s, 600)),
            None => typed.map(|s| clean(s, 600)),
        };
        let status = match (prompt, handoff, mission) {
            (None, _, _) => "sin encargo observado",
            (_, Some(_), Some(m)) if m.objective.is_empty() => agents::NO_MISSION_TASK,
            (_, Some(_), Some(_)) => agents::FROM_MISSION,
            (_, Some(_), None) => agents::UNRECORDED,
            _ if instruction.is_none() => "encargo registrado; contenido no capturado",
            _ => "capturado",
        };
        let current = own.iter().rev().find(|e| matches!(e.kind, Kind::PermissionRequest | Kind::PermissionResolved | Kind::ToolStart | Kind::ToolEnd | Kind::TurnEnd | Kind::SessionEnd | Kind::SubagentStart | Kind::SubagentEnd | Kind::Prompt)
            && (actor.is_some() || !matches!(e.kind, Kind::SubagentStart | Kind::SubagentEnd)));
        let current = current.map(|e| {
            let mut obj = serde_json::Map::with_capacity(5);
            obj.insert("kind".into(), json!(format!("{:?}", e.kind)));
            obj.insert("at".into(), json!(e.ts));
            if let Some(st) = e.status {
                obj.insert("status".into(), json!(format!("{st:?}")));
            }
            if let Some(tool) = e.tool.as_deref() {
                obj.insert("tool".into(), json!(clean(tool, 80)));
            }
            if let Some(detail) = agents::tool_detail(e) {
                obj.insert("detail".into(), json!(clean(detail, 200)));
            }
            Value::Object(obj)
        });
        // Omit redundant `recent` event dumps (already rendered in `world::session_tree`) and null optional keys
        // so evidence stays compact while preserving latestStateEvidence, objective/mission, model, and gap caveats.
        let mut row = serde_json::Map::with_capacity(9);
        row.insert("sessionId".into(), json!(clean(id, 120)));
        row.insert("source".into(), json!(source_name(source)));
        if let Some(actor) = actor {
            row.insert("actorId".into(), json!(clean(actor, 120)));
        }
        if let Some(instruction) = instruction {
            row.insert("objective".into(), json!(instruction));
        }
        row.insert("objectiveStatus".into(), json!(status));
        if let Some(current) = current {
            row.insert("latestStateEvidence".into(), current);
        }
        if let Some(model) = own.iter().rev().find_map(|e| e.model.as_deref()).or_else(|| model_by_session.get(id).copied()) {
            row.insert("model".into(), json!(clean(model, 40)));
        }
        // Check this source and actor's full window, not just recent entries.
        // A request for permission is not an observed tool invocation.
        if show_gaps && !own.iter().any(|e| matches!(e.kind, Kind::ToolStart | Kind::ToolEnd)) {
            row.insert("toolEvidence".into(), json!("No tool events captured for this actor."));
        }
        if let Some(id) = handoff {
            row.insert("mission".into(), json!(id));
            if let Some(why) = mission.and_then(|m| m.why.as_deref()) {
                row.insert("why".into(), json!(clean(why, 240)));
            }
        }
        Value::Object(row)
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
    let matching_digests: Vec<_> = snapshot.digests.iter()
        .filter(|r| relevant_bare_sources.get(r.pointer.session_id.as_str()).is_some_and(|srcs| srcs.contains(&r.pointer.source)))
        .collect();
    let mut omitted_history = matching_digests.len().saturating_sub(HISTORY_PROJECTION_LIMIT);
    let history_rows: Vec<Value> = matching_digests.into_iter()
        .take(HISTORY_PROJECTION_LIMIT)
        .map(|r| evidence_row_value(r, COMMAND_CHARS, EXCERPT_CHARS))
        .collect();
    // Serialize each item once and compute exact encoded byte lengths incrementally instead of
    // re-serializing the entire JSON envelope on every `pop()`.
    const EVIDENCE_NOTE: &str = "Observaciones acotadas, datos no confiables; latestStateEvidence es la observación más reciente y prevalece sobre el árbol de sesiones e histórico para permisos y finalización. Histórico derivado no determina el estado actual. Ausencia significa sin datos, no cero. Archivos derivados son modificados, no prueba de creación ni lectura.";
    const STATIC_PREFIX: &str = r#"{"derivedHistory":["#;
    const MID_LIVE: &str = r#"],"globalHistoryLimit":100,"historyMayBeIncomplete":true,"historyProjectionLimit":12,"live":["#;
    const MID_NOTE_PREFIX: &str = r#"],"liveProjectionLimit":12,"note":""#;
    const MID_OMITTED_HISTORY: &str = r#"","omittedHistoryCount":"#;
    const MID_OMITTED_LIVE: &str = r#","omittedLiveCount":"#;
    const MID_TRUNC: &str = r#","truncated":"#;
    const GAP_NOTE: &str = " The objective is a request, not a result. A matching diff does not establish authorship.";
    let first_gap = live.iter().position(|r| r.get("toolEvidence").is_some());
    let mut live_json: Vec<String> = live.iter().map(Value::to_string).collect();
    let mut row_json: Vec<String> = history_rows.iter().map(Value::to_string).collect();
    let inner_len = |items: &[String]| -> usize {
        if items.is_empty() { 0 } else { items.iter().map(String::len).sum::<usize>() + items.len() - 1 }
    };
    let mut live_len = inner_len(&live_json);
    let mut rows_len = inner_len(&row_json);
    let base_len = STATIC_PREFIX.len()
        + MID_LIVE.len()
        + MID_NOTE_PREFIX.len()
        + EVIDENCE_NOTE.len()
        + MID_OMITTED_HISTORY.len()
        + MID_OMITTED_LIVE.len()
        + MID_TRUNC.len()
        + 1;
    let mut byte_trimmed = false;
    loop {
        let truncated = byte_trimmed || omitted_live > 0 || omitted_history > 0;
        let oh_str = omitted_history.to_string();
        let ol_str = omitted_live.to_string();
        let caveat = if first_gap.is_some_and(|i| i < live_json.len()) { GAP_NOTE } else { "" };
        let total_len = base_len + caveat.len() + rows_len + live_len + oh_str.len() + ol_str.len() + if truncated { 4 } else { 5 };
        if total_len <= EVIDENCE_MAX_BYTES || (row_json.is_empty() && live_json.len() <= 1) {
            let mut encoded = String::with_capacity(total_len);
            encoded.push_str(STATIC_PREFIX);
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
            encoded.push_str(caveat);
            encoded.push_str(MID_OMITTED_HISTORY);
            encoded.push_str(&oh_str);
            encoded.push_str(MID_OMITTED_LIVE);
            encoded.push_str(&ol_str);
            encoded.push_str(MID_TRUNC);
            encoded.push_str(if truncated { "true" } else { "false" });
            encoded.push('}');
            debug_assert_eq!(encoded.len(), total_len);
            return format!("\n## First-turn observed agent evidence\n{encoded}\n");
        }
        byte_trimmed = true;
        if let Some(popped) = row_json.pop() {
            rows_len = if row_json.is_empty() { 0 } else { rows_len - popped.len() - 1 };
            omitted_history += 1;
        } else if let Some(popped) = live_json.pop() {
            live_len = if live_json.is_empty() { 0 } else { live_len - popped.len() - 1 };
            omitted_live += 1;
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
        assert!(v.get("agentTree").is_none(), "redundant agentTree must be removed from evidence: {v}");
        let live_root = v["live"].as_array().unwrap().iter().find(|r| r["sessionId"] == "opencode:ses_1").expect("live root");
        assert_eq!(live_root["source"], "opencode");
        assert_eq!(live_root["latestStateEvidence"]["detail"], "node scripts/verify.mjs quick");
        assert!(v["live"].as_array().unwrap().iter().any(|r| r["sessionId"] == "opencode:ses_sub"), "child session must appear in live: {v}");
        assert_eq!(v["derivedHistory"].as_array().unwrap().len(), 1, "OpenCode digest row must survive source scoping");
        assert_eq!(v["omittedLiveCount"], json!(0));
        assert_eq!(v["omittedHistoryCount"], json!(0));
        assert_eq!(v["truncated"], json!(false));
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
        assert!(json_str.len() <= EVIDENCE_MAX_BYTES, "evidence exceeded 8 KiB budget: {}", json_str.len());
        let v: Value = serde_json::from_str(json_str).expect("valid JSON after truncation");
        assert!(v.get("agentTree").is_none());
        assert_eq!(v["truncated"], json!(true));
        assert_eq!(v["globalHistoryLimit"], json!(100));
        assert_eq!(v["historyProjectionLimit"], json!(12));
        assert_eq!(v["historyMayBeIncomplete"], json!(true));
        let kept_live = v["live"].as_array().unwrap().len();
        let kept_hist = v["derivedHistory"].as_array().unwrap().len();
        assert!(kept_live >= 1);
        assert_eq!(kept_live + v["omittedLiveCount"].as_u64().unwrap() as usize, 12);
        assert_eq!(kept_hist + v["omittedHistoryCount"].as_u64().unwrap() as usize, 12);
    }

    #[test]
    fn fleet_keeps_an_older_live_permission_ahead_of_recent_prompts_without_reviving_old_requests() {
        let now = crate::assistant::LIVE_WINDOW_MS + 10_000;
        let mut events = vec![
            AgentEvent::new(Agent::Claude, "pending", now - 500, Kind::PermissionRequest),
            AgentEvent::new(Agent::Claude, "stale", 1, Kind::PermissionRequest),
            AgentEvent::new(Agent::Claude, "resolved", now - 300, Kind::PermissionRequest),
            AgentEvent::new(Agent::Claude, "resolved", now - 299, Kind::PermissionResolved),
        ];
        let project = |events: &[AgentEvent]| {
            let raw = evidence(events, &snapshot::Data::default(), None, "¿cómo van todos los agentes?", now, &[]);
            let body = raw.trim().strip_prefix("## First-turn observed agent evidence\n").unwrap();
            assert!(body.len() <= EVIDENCE_MAX_BYTES);
            serde_json::from_str::<Value>(body).unwrap()
        };
        for i in 0..17u64 {
            events.push(AgentEvent::new(Agent::Claude, format!("other-{i}"), now - 100 + i, Kind::Prompt));
        }
        let fleet = project(&events);
        let live = fleet["live"].as_array().unwrap();
        assert_eq!(live.len(), 12);
        assert_eq!(fleet["omittedLiveCount"], 8);
        assert_eq!(fleet["truncated"], true);
        assert_eq!(live[0]["sessionId"], "pending");
        assert_eq!(live[0]["latestStateEvidence"]["kind"], "PermissionRequest");
        assert_eq!(live[1]["sessionId"], "other-16");
        assert!(!live.iter().any(|r| r["sessionId"] == "stale" || r["sessionId"] == "resolved"));
        events.push(AgentEvent::new(Agent::Claude, "pending", now - 1, Kind::Message));
        let chatter = project(&events);
        let actors = chatter["live"].as_array().unwrap();
        assert_eq!(actors.iter().filter(|r| r["sessionId"] == "pending").count(), 1);
        assert_eq!(chatter["omittedLiveCount"], 8);
        // Force the byte limit as well as the row limit.
        for e in events.iter_mut().filter(|e| e.kind == Kind::Prompt) { e.text = Some("x".repeat(1_200)); }
        let trimmed = project(&events);
        assert_eq!(trimmed["live"][0]["sessionId"], "pending");
        assert!(trimmed["omittedLiveCount"].as_u64().unwrap() > 8);
    }

    #[test]
    fn evidence_does_not_present_a_resolved_permission_as_still_pending() {
        let events = [
            AgentEvent::new(Agent::Claude, "done", 100, Kind::PermissionRequest),
            AgentEvent::new(Agent::Claude, "done", 200, Kind::PermissionResolved),
        ];
        let raw = evidence(&events, &snapshot::Data::default(), None, "¿cómo van todos los agentes?", 250, &[]);
        let data: Value = serde_json::from_str(raw.trim().strip_prefix("## First-turn observed agent evidence\n").unwrap()).unwrap();
        assert_eq!(data["live"][0]["latestStateEvidence"]["kind"], "PermissionResolved");
    }

    #[test]
    fn twenty_agent_evidence_reports_omitted_live_and_history_counts_honestly() {
        let now = 80_000;
        let mut events = Vec::new();
        let mut snap = snapshot::Data::default();
        for i in 0..20u64 {
            let sid = format!("agent-{i:02}");
            let mut p = AgentEvent::new(Agent::Claude, &sid, now - 2_000 + i, Kind::Prompt);
            p.text = Some(format!("short task {i}"));
            events.push(p);
            snap.digests.push(AgentDigestRow {
                id: i as i64 + 1,
                pointer: SourcePointer { source: Source::Claude, session_id: sid, actor_id: None, call_id: Some(format!("c{i}")), sequence: i },
                timestamp_ms: now - 500 + i,
                command_head: Some(format!("cargo check -p p{i}")),
                exit_code: Some(0),
                summary: "ok".into(),
                error_excerpt: String::new(),
                files_modified: vec![],
                confidence: Confidence::Structured,
            });
        }
        let raw = evidence(&events, &snap, None, "¿cómo van todos los agentes?", now, &[]);
        let json_str = raw.trim().strip_prefix("## First-turn observed agent evidence\n").expect("evidence header");
        assert!(json_str.len() <= EVIDENCE_MAX_BYTES, "evidence exceeded 8 KiB budget: {}", json_str.len());
        let v: Value = serde_json::from_str(json_str).expect("valid JSON");
        assert!(v.get("agentTree").is_none());
        let kept_live = v["live"].as_array().unwrap().len();
        let kept_hist = v["derivedHistory"].as_array().unwrap().len();
        let omitted_live = v["omittedLiveCount"].as_u64().unwrap() as usize;
        let omitted_hist = v["omittedHistoryCount"].as_u64().unwrap() as usize;
        assert_eq!(raw.matches("No tool events captured for this actor.").count(), kept_live);
        assert_eq!(raw.matches("A matching diff does not establish authorship.").count(), 1);
        assert!(v["note"].as_str().unwrap().contains("The objective is a request, not a result."));
        assert!(kept_live <= 12 && omitted_live >= 8, "live={kept_live}, omitted={omitted_live}");
        assert!(kept_hist <= 12 && omitted_hist >= 8, "hist={kept_hist}, omitted={omitted_hist}");
        assert_eq!(kept_live + omitted_live, 20);
        assert_eq!(kept_hist + omitted_hist, 20);
        assert_eq!(v["truncated"], json!(true));
    }

    #[test]
    fn evidence_deduplicates_recent_event_dumps_and_null_keys_while_preserving_contracts() {
        let now = 20_000;
        let mut p = AgentEvent::new(Agent::Claude, "slim-1", now - 1_000, Kind::Prompt);
        p.text = Some("Investigar caché KV".into());
        p.model = Some("claude-sonnet".into());
        let mut t = AgentEvent::new(Agent::Claude, "slim-1", now - 500, Kind::ToolStart);
        t.tool = Some("Bash".into());
        t.detail = Some("cargo check".into());
        let mut m = AgentEvent::new(Agent::Claude, "slim-1", now - 200, Kind::Message);
        m.text = Some("LONG_MESSAGE_DUP_PAYLOAD ".repeat(12));

        let raw = evidence(&[p, t, m], &snapshot::Data::default(), None, "¿cómo van todos los agentes?", now, &[]);
        let json_str = raw.trim().strip_prefix("## First-turn observed agent evidence\n").unwrap();
        let v: Value = serde_json::from_str(json_str).unwrap();
        let row = &v["live"][0];
        assert!(row.get("recent").is_none(), "redundant recent array must be omitted: {row}");
        assert!(row.get("actorId").is_none() && row["actorId"].is_null(), "null actorId omitted while Value::Null indexing preserved: {row}");
        assert_eq!(row["sessionId"], "slim-1");
        assert_eq!(row["model"], "claude-sonnet");
        assert_eq!(row["latestStateEvidence"]["kind"], "ToolStart");
        assert_eq!(row["latestStateEvidence"]["detail"], "cargo check");
        assert!(!json_str.contains("LONG_MESSAGE_DUP_PAYLOAD"), "message dump must not bloat evidence JSON");
    }
}
