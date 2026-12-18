//! Read-only projection of a dispatch, its bound session, and current Git. No extra history is stored.
use super::{clean, diff, Mission};
use crate::aether::{agents, mission_question, read_progress, Aether};
use crate::agent_digest::extract::Source;
use crate::model::{Agent, AgentEvent, Kind};
use crate::persistence::{agent_digest::DigestFilter, MissionBrief};
use serde_json::{json, Value};
use std::collections::HashMap;

const KEEP_ENTRIES: usize = 20;
const OFFER: &str = "Veo qué cambió, pero no quedó registrado por qué. ¿Quieres que se lo pregunte al agente de esta misión?";

// Query only the provider and identity that produced the bound stream, not another provider with the same bare ID.
fn digest_source(e: &AgentEvent) -> Option<Source> {
    if e.source.as_deref() == Some("gentle-shell") { return Some(Source::Pi); }
    match e.agent {
        Agent::Claude => Some(Source::Claude), Agent::Codex => Some(Source::Codex),
        Agent::Opencode => Some(Source::OpenCode), Agent::Agy => Some(Source::Agy), Agent::Deepseek => None,
    }
}

/// Explicit statements in visible messages only. In particular `Kind::Reasoning` is not a report.
fn reports_rationale(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim().to_lowercase();
        ["motivo:", "razón:", "rationale:", "reason:"]
            .iter().any(|prefix| line.strip_prefix(prefix).is_some_and(|rest| !rest.trim().is_empty()))
            || ["decidí ", "i decided "].iter().any(|prefix| line.starts_with(prefix))
                && [" porque ", " because "].iter().any(|cause| line.split_once(cause).is_some_and(|(_, rest)| !rest.trim().is_empty()))
    })
}

pub(super) fn linked_session<'a>(terminals: &'a [crate::terminal::protocol::SessionInfo], mission: &Mission) -> Option<&'a str> {
    if mission.hosted.is_empty() { return None; }
    let mut hosts = terminals.iter().filter(|t| t.id == mission.hosted);
    let session = hosts.next()?.linked_session_id.as_deref()?;
    if session.is_empty() || hosts.next().is_some() || terminals.iter().any(|t| t.id != mission.hosted && t.linked_session_id.as_deref() == Some(session)) { return None; }
    Some(session)
}

pub(super) fn present(aether: &Aether, brief: &MissionBrief, session: Option<&agents::MissionSession<'_>>,
    git: Option<&diff::MissionDiff>, now: u64) -> Value {
    let mut entries = vec![json!({"kind": "request", "atMs": brief.created_ms, "source": "dispatch",
        "objective": brief.objective, "why": brief.why})];
    let mut gaps = vec!["completion"];
    let (mut has_rationale, mut has_result, mut has_files, mut reported, mut blocked) = (false, false, false, false, false);
    let mut last = session.map(|s| s.last_ms);
    let mut truncated = false;
    if session.and_then(|s| s.received_ms).is_none() { gaps.push("reception"); }
    if let Some(session) = session {
        let id = &session.id;
        if let Some(at) = session.received_ms {
            entries.push(json!({"kind": "reception", "atMs": at, "source": "session_prompt", "session": id, "binding": session.binding}));
        }
        let first = session.events[0];
        let raw_id = read_progress::bare_session_id(&first.session_id);
        let source = digest_source(first);
        let results = source.and_then(|source| aether.assistant.memory()?.agent_digest_status(DigestFilter {
            source: Some(source), session_id: Some(raw_id), since_ms: Some(first.ts), until_ms: Some(session.last_ms), ..DigestFilter::all()
        }, 100).ok()).unwrap_or_default();
        let mut commands = HashMap::new();
        let mut retrospective_turn = false;
        for e in &session.events {
            let tool = e.tool.as_deref().unwrap_or("");
            let detail = || agents::activity_detail(e).filter(|s| !s.is_empty());
            let entry = match e.kind {
                Kind::Prompt => {
                    retrospective_turn = e.text.as_deref().is_some_and(|t| t.starts_with(mission_question::PREFIX));
                    None
                }
                Kind::Message if !retrospective_turn => e.text.as_deref().map(|text| {
                    let reason = reports_rationale(text);
                    let text = clean(text, 360);
                    if text.is_empty() { return Value::Null; }
                    has_rationale |= reason;
                    reported = true;
                    json!({"kind": "said", "atMs": e.ts, "source": "agent_report", "session": id, "text": text, "explicitRationale": reason})
                }).filter(|e| !e.is_null()),
                Kind::ToolStart if agents::is_shell(tool) => {
                    let command = detail();
                    if let Some(call) = e.call_id.as_deref() { commands.insert(call, (*e, command.clone())); }
                    Some(json!({"kind": "command_started", "atMs": e.ts, "source": "session_tool", "session": id, "command": command}))
                }
                Kind::ToolEnd => e.call_id.as_deref().and_then(|call| commands.remove(call).map(|(start, command)| {
                    let digest = results.iter().find(|r| r.pointer.actor_id.is_none() && r.pointer.call_id.as_deref() == Some(call)
                        && r.timestamp_ms >= start.ts && r.timestamp_ms <= e.ts && digest_source(start) == source && digest_source(e) == source);
                    let code = digest.and_then(|r| r.exit_code);
                    let ok = code.map(|n| n == 0).or_else(|| agents::verdict(e.status));
                    has_result |= ok.is_some();
                    json!({"kind": "command_result", "atMs": digest.filter(|_| code.is_some()).map_or(e.ts, |r| r.timestamp_ms),
                        "source": if code.is_some() { "agent_digest" } else { "session_tool" }, "session": id,
                        "command": command, "exitCode": code, "ok": ok})
                })),
                Kind::ToolStart if agents::is_edit(tool) => detail().map(|file| {
                    json!({"kind": "file_edit_attempt", "atMs": e.ts, "source": "session_tool", "session": id, "file": file})
                }),
                Kind::PermissionRequest | Kind::Error => {
                    blocked = true;
                    Some(json!({"kind": "blocker", "atMs": e.ts, "source": "session_event", "session": id,
                        "event": if e.kind == Kind::PermissionRequest { "permission_requested" } else { "error" }, "detail": detail()}))
                }
                _ => None,
            };
            if let Some(entry) = entry { entries.push(entry); }
        }
    }
    if let Some(git) = git.filter(|git| !git.is_empty()) {
        let mut files: Vec<_> = git.committed.iter().map(|c| clean(&c.path, 140))
            .chain(git.uncommitted.iter().map(|(file, _)| clean(file, 140))).collect();
        files.sort();
        files.dedup();
        truncated |= git.truncated || files.len() > super::SUMMARY_FILES;
        files.truncate(super::SUMMARY_FILES);
        has_files = true;
        entries.push(json!({"kind": "worktree_diff", "atMs": now, "source": "git_worktree", "files": files}));
    }
    // Only the existing confirmed/audited exchange reader can provide a retrospective explanation.
    for explanation in aether.mission_later_explanations(&brief.id) {
        let Ok(record) = serde_json::to_value(explanation) else { continue };
        let Some(ms) = record["answeredAt"].as_str().and_then(crate::timeutil::parse_iso_ms) else { continue };
        last = Some(last.map_or(ms, |prior| prior.max(ms)));
        entries.push(json!({"kind": "retrospective", "atMs": ms, "source": "confirmed_mission_exchange", "record": record}));
    }
    if !has_rationale { gaps.push("original_rationale"); }
    if !has_result { gaps.push("command_result"); }
    if !has_files { gaps.push("files"); }
    if !reported { gaps.push("agent_report"); }
    if !blocked { gaps.push("blocker_not_observed"); }
    if last.is_none() { gaps.push("last_activity"); }
    entries.sort_by_key(|e| e["atMs"].as_u64().unwrap_or(0));
    let mut history = json!({"entries": entries, "gaps": gaps, "lastActivityMs": last, "truncated": truncated,
        "offer": (has_files && !has_rationale && !entries.iter().any(|e| e["kind"] == "retrospective")).then_some(OFFER)});
    while history["entries"].as_array().is_some_and(|entries| entries.len() > KEEP_ENTRIES) { trim(&mut history); }
    history
}

/// Keep dispatch, reception and the Git snapshot while dropping the oldest session details first.
pub(super) fn trim(history: &mut Value) -> bool {
    let Some(entries) = history["entries"].as_array_mut() else { return false };
    let Some(index) = entries.iter().position(|e| !matches!(e["kind"].as_str(), Some("request" | "reception" | "worktree_diff"))) else { return false };
    entries.remove(index);
    history["truncated"] = Value::Bool(true);
    true
}

fn partial(rows: &[Value]) -> Value {
    let summaries: Vec<_> = rows.iter().map(|row| {
        let mut summary = json!({});
        for key in ["mission", "slug", "agent", "startedMs", "isolation", "state", "phase",
            "deliveryPhase", "terminalState", "completion"] {
            if let Some(value) = row.get(key) { summary[key] = value.clone(); }
        }
        summary
    }).collect();
    json!({
        "state": "missions", "truncated": true, "rows": summaries,
        "note": "Datos parciales: el envío, la salida y la inactividad no prueban que la tarea esté completa."
    })
}

fn fits(value: &Value, budget: usize) -> Option<String> {
    let text = value.to_string();
    (text.chars().count() <= budget).then_some(text)
}

/// Prefer a comparable status for each mission to details about only the newest.
/// Keep the verification outcome even when the receipt itself cannot fit.
pub(super) fn compact_group(rows: &[Value], budget: usize) -> Option<String> {
    let mut out = partial(rows);
    for key in ["next", "receipt"] {
        if let Some(text) = fits(&out, budget) { return Some(text); }
        for row in out["rows"].as_array_mut().unwrap() {
            if let Some(c) = row["completion"].as_object_mut() { c.remove(key); }
        }
    }
    fits(&out, budget)
}

/// Even the protected history entries and the full explanatory notes can exceed
/// the budget. Return a projection, never a sliced JSON string or a false empty list.
pub(super) fn compact(row: &Value, budget: usize) -> String {
    let mut out = partial(std::slice::from_ref(row));
    if let Some(text) = fits(&out, budget) { return text; }
    if let Some(c) = out["rows"][0]["completion"].as_object_mut() {
        c.remove("next");
        c.remove("receipt");
    }
    for key in ["agent", "startedMs", "isolation", "state", "phase", "slug"] {
        if let Some(text) = fits(&out, budget) { return text; }
        out["rows"][0].as_object_mut().unwrap().remove(key);
    }
    if let Some(text) = fits(&out, budget) { return text; }
    let minimal = json!({"state":"missions", "truncated":true, "rows":[{"mission":row["mission"]}]});
    fits(&minimal, budget).or_else(|| fits(&json!({"state":"missions","truncated":true}), budget)).unwrap_or_else(|| "{}".into())
}
