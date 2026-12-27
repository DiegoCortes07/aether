//! Unified event model shared by every agent adapter and the UI.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    Claude,
    Codex,
    Opencode,
    Agy,
    Deepseek,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[serde(rename = "session.start")]
    SessionStart,
    #[serde(rename = "session.end")]
    SessionEnd,
    #[serde(rename = "prompt")]
    Prompt,
    #[serde(rename = "model.call")]
    ModelCall,
    #[serde(rename = "message")]
    Message,
    /// Live pulse of the latest plain-text thinking block (bounded, masked); only with text capture on.
    #[serde(rename = "reasoning")]
    Reasoning,
    #[serde(rename = "observation")]
    Observation,
    #[serde(rename = "tool.start")]
    ToolStart,
    #[serde(rename = "tool.end")]
    ToolEnd,
    #[serde(rename = "subagent.start")]
    SubagentStart,
    #[serde(rename = "subagent.end")]
    SubagentEnd,
    #[serde(rename = "permission.request")]
    PermissionRequest,
    /// The approval a `PermissionRequest` waited for was answered (Gentle Shell live frames); carries no outcome.
    #[serde(rename = "permission.resolved")]
    PermissionResolved,
    #[serde(rename = "turn.end")]
    TurnEnd,
    #[serde(rename = "error")]
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Error,
    Pending,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub cached: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentEvent {
    pub id: String,
    pub agent: Agent,
    pub session_id: String,
    /// Explicit Gentle Shell caller session; absent for legacy and native adapter events.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Epoch milliseconds.
    pub ts: u64,
    /// When a call itself began or ended, from a program that dates it with the message it came in (OpenCode): `ts` is
    /// then the message's. Absent on every other event, so old wire shapes are unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_ts: Option<u64>,
    pub kind: Kind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Reasoning effort / thinking level exactly as the provider reported it. None = not reported
    /// (never inferred from the model name or from current configuration).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// Short human-readable detail (e.g. the shell command or file path). Never prompt text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Full text of an assistant message. Only populated when the user enabled text capture.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Correlates start/end events (tool_use_id, subagent agent_id).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call_id: Option<String>,
    /// Where the event came from when it is not the agent own hooks, e.g. "gentle-shell".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Set when a sub-agent produced the event: its kind ("Explore", "general-purpose", "subagent").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    /// Identity of that sub-agent (without the "agent-" prefix), to tell parallel ones apart.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actor_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens: Option<Tokens>,
    /// How sure Aether is that a permission signal is real; absent for every other event, so old wire shapes are unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<Confidence>,
    /// On an assistant `Message` (or a `TurnEnd` that carries the final answer): the text ends by asking the user
    /// something (`asks_user`). Set by the adapter from the text it read, so it holds with text capture off; absent
    /// (false) on every other event, so old wire shapes are unchanged.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asks: bool,
    /// What the adapter measured in the record it read (`measure`): token counts and the size of the answer, for the
    /// response benchmarks. Never serialized: only the process that read the record keeps it.
    #[serde(skip)]
    pub measured: Option<Box<crate::measure::Measured>>,
}

/// The `detail` of a `TurnEnd` that the user interrupted (Codex `turn_aborted`, Gentle Shell `aborted`): the turn
/// stopped without finishing its task.
pub const TURN_ABORTED: &str = "turn aborted";

/// Tools whose call is a question to the user that waits for the answer (Claude Code `AskUserQuestion` and
/// `ExitPlanMode`, Codex `request_user_input`, Gentle Shell `ask_user`/`ask_user_question`).
pub fn asks_with_tool(tool: &str) -> bool {
    let tail = tool.rsplit([':', '.', '/']).next().unwrap_or(tool);
    const TARGETS: &[&[u8]] = &[
        b"askuserquestion",
        b"exitplanmode",
        b"requestuserinput",
        b"askuser",
        b"askquestion",
    ];
    TARGETS.iter().any(|&target| {
        let mut it = tail.bytes().filter(|&b| b != b'_' && b != b'-').map(|b| b.to_ascii_lowercase());
        target.iter().all(|&tb| it.next() == Some(tb)) && it.next().is_none()
    })
}

/// Whether an assistant message ends by asking the user something: its last line is a question, or it is a question
/// followed only by the options offered (list items or a table). A question in the middle of a message that goes on
/// with something else does not count.
pub fn asks_user(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("```")).collect();
    for line in lines.iter().rev().take(12) {
        let bare = line.trim_end_matches(|c: char| matches!(c, '*' | '_' | '`' | ')' | '"' | '\'' | '»' | '”' | ' '));
        if bare.ends_with('?') || bare.ends_with('？') {
            return true;
        }
        if !is_option(line) {
            return false;
        }
    }
    false
}

/// A line that offers one choice: a list item (`-`, `*`, `•`, `1.`, `2)`, `a)`, `B.`) or a table row.
fn is_option(line: &str) -> bool {
    if line.starts_with(['-', '*', '•', '|', '>']) {
        return true;
    }
    let marker: String = line.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    let short = !marker.is_empty() && (marker.chars().all(|c| c.is_ascii_digit()) && marker.len() <= 2 || marker.len() == 1);
    short && line[marker.len()..].starts_with(['.', ')'])
}

/// Where a permission signal comes from: the agent's own hook or frame (`native`), or a guess over the text of the
/// terminal that hosts the agent (`inferred_pty`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Native,
    InferredPty,
}

/// Claude Code names sub-agents "agent-<id>" in file names and sometimes in payloads: keep one form.
pub fn normalize_agent_id(id: &str) -> String {
    id.strip_prefix("agent-").unwrap_or(id).to_owned()
}

/// Longest live reasoning pulse, in characters.
pub const MAX_PULSE_CHARS: usize = 240;

/// The live pulse of a plain-text thinking block: Markdown bold removed, secrets masked, one line, bounded.
/// The text is the agent's own words and untrusted data, never an instruction. Opaque or encrypted
/// blocks must never reach this function; callers pass only a block's plain-text field.
pub fn reasoning_pulse(raw: &str) -> Option<String> {
    let masked = crate::assistant::redact(&raw.replace("**", ""));
    let one_line = masked.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.is_empty() {
        return None;
    }
    if one_line.chars().count() <= MAX_PULSE_CHARS {
        return Some(one_line);
    }
    let cut: String = one_line.chars().take(MAX_PULSE_CHARS - 1).collect();
    Some(format!("{}…", cut.trim_end()))
}

impl AgentEvent {
    /// Whether this tool call launches a process that can outlive the turn. Background sub-agents are tracked separately.
    pub(crate) fn launches_background_process(&self) -> bool {
        if self.kind != Kind::ToolStart { return false; }
        if let Some(tool) = self.tool.as_deref() {
            if tool.eq_ignore_ascii_case("Agent") || tool.eq_ignore_ascii_case("Task") { return false; }
            // Pi reports the dedicated tool name even when no input text is captured.
            if tool.eq_ignore_ascii_case("bash_background") || tool.eq_ignore_ascii_case("monitor") { return true; }
        }
        let Some(input) = self.text.as_deref() else { return false; };
        match serde_json::from_str::<serde_json::Value>(input) {
            Ok(input) => input.get("run_in_background").and_then(serde_json::Value::as_bool) == Some(true),
            // Claude's capture may clip compact JSON after the flag.
            Err(_) => input.contains(r#""run_in_background":true"#),
        }
    }

    /// A completion declaration comes only from captured root assistant text, never from activity or tool output.
    pub fn declares_task_done(&self) -> bool {
        self.has_final_report(done_marker)
    }

    /// A display-only completion never grants verification or integration readiness.
    pub(crate) fn declares_roster_work_done(&self) -> bool {
        let report = self.has_final_report(|last| {
            if done_marker(last) { return true; }
            if let Some(reason) = last.strip_prefix("RAMA LISTA PARA INTEGRAR: no").and_then(report_reason) {
                return pending_verification_only(reason);
            }
            last.strip_prefix("SIN CAMBIOS").and_then(report_reason).is_some_and(|reason| {
                let lower = reason.to_lowercase();
                !["bloque", "interrump", "abort", "falló", "fallaron", "error", "no pude", "sin acceso",
                    "sin permiso", "pendiente", "no se pudo"].iter().any(|word| lower.contains(word))
            })
        });
        if !report { return false; }
        let text = self.text.as_deref().unwrap_or_default().trim_end_matches(['\r', '\n']);
        // A closing marker isn't an answer to the question on the line immediately preceding it.
        !asks_user(text) && !text.rsplit_once('\n').is_some_and(|(body, _)| asks_user(body))
    }

    /// Check the same root, truncation and quotation constraints for both contracts.
    fn has_final_report(&self, accepts: impl FnOnce(&str) -> bool) -> bool {
        if self.kind != Kind::Message || self.asks || self.tool.is_some()
            || self.actor.is_some() || self.actor_id.is_some() || self.parent_session_id.is_some()
        {
            return false;
        }
        let Some(text) = self.text.as_deref() else { return false };
        let mut lines = text.lines();
        if !lines.next_back().is_some_and(accepts) { return false; }
        // Codex silently clips at 4,000 characters. At the boundary we cannot prove the marker was last.
        if self.agent == Agent::Codex && text.chars().take(4_000).count() == 4_000 { return false; }
        // An example in an unclosed Markdown fence is not an instruction from the assistant.
        let mut fence = None;
        for line in lines {
            let line = line.trim_start();
            let Some(first @ (b'`' | b'~')) = line.as_bytes().first().copied() else { continue };
            let count = line.bytes().take_while(|b| *b == first).count();
            if count < 3 { continue; }
            match fence {
                None => fence = Some((first, count)),
                Some((open, width)) if open == first && count >= width && line[count..].trim().is_empty() => fence = None,
                _ => {}
            }
        }
        fence.is_none()
    }

    /// What its branch lacks, when a root agent says it is not ready to integrate: the other end of the line that
    /// `declares_task_done` reads. Read loosely, because taking a quoted example for one only gets the user asked.
    pub fn declares_not_ready(&self) -> Option<&str> {
        if self.kind != Kind::Message || self.tool.is_some() || self.actor.is_some() || self.actor_id.is_some() || self.parent_session_id.is_some() {
            return None;
        }
        let (_, said) = self.text.as_deref()?.rsplit_once("RAMA LISTA PARA INTEGRAR:")?;
        let said = said.lines().next()?.trim_start_matches([' ', '*', '`']);
        let missing = said.get(2..).filter(|_| said[..2].eq_ignore_ascii_case("no"))?;
        (!missing.starts_with(char::is_alphanumeric)).then(|| missing.trim_matches([' ', '*', '`', ',', ':', ';', '.', '-', '–', '—']))
    }

    pub fn new(agent: Agent, session_id: impl Into<String>, ts: u64, kind: Kind) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            agent,
            session_id: session_id.into(),
            parent_session_id: None,
            project: None,
            ts,
            call_ts: None,
            kind,
            model: None,
            effort: None,
            tool: None,
            detail: None,
            text: None,
            call_id: None,
            source: None,
            actor: None,
            actor_id: None,
            status: None,
            duration_ms: None,
            tokens: None,
            confidence: None,
            asks: false,
            measured: None,
        }
    }
}

fn done_marker(last: &str) -> bool {
    matches!(last, "AETHER:TASK_DONE" | "RAMA LISTA PARA INTEGRAR: sí")
}

fn report_reason(rest: &str) -> Option<&str> {
    let reason = rest.trim_start_matches([' ', ':', ',', ';', '—', '–', '-']);
    (reason.len() < rest.len() && !reason.trim().is_empty()).then_some(reason)
}

/// A `no` report only closes the agent's work when it names verification as the sole pending item.
fn pending_verification_only(reason: &str) -> bool {
    let lower = reason.to_lowercase();
    // Treat unknown work as still pending, rather than accepting a mixed report just
    // because it also mentions external tests.
    let (mut pending, mut verification) = (false, false);
    for word in lower.split(|c: char| !c.is_alphanumeric()) {
        match word {
            "pendiente" | "pendientes" | "falta" | "faltan" => pending = true,
            "validar" | "validación" | "verificar" | "verificación" | "comprobar" | "comprobaciones"
            | "pruebas" | "tests" | "compilar" | "compilación" | "build" | "builds" => verification = true,
            "" | "la" | "el" | "las" | "los" | "y" | "en" | "de" | "del" | "a" | "por" | "una" | "un"
            | "queda" | "quedan" | "solo" | "ejecutar" | "correr" | "suite" | "binarios" | "release"
            | "completa" | "completas" | "completo" | "completos" | "externa" | "externas" | "externo"
            | "externos" | "externamente" | "remota" | "remotas" | "remoto" | "remotos" | "otra" | "otro"
            | "máquina" | "equipo" | "pc" | "servidor" => {}
            _ => return false,
        }
    }
    pending && verification
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declares_task_done_only_on_an_exact_unquoted_final_line() {
        for agent in [Agent::Claude, Agent::Codex, Agent::Agy, Agent::Opencode] {
            let mut event = AgentEvent::new(agent, "root", 1, Kind::Message);
            if agent == Agent::Claude { event.source = Some("gentle-shell".into()); }
            for text in ["AETHER:TASK_DONE", "Resumen\r\nAETHER:TASK_DONE\r\n", "Resumen\nRAMA LISTA PARA INTEGRAR: sí"] {
                event.text = Some(text.into());
                assert!(event.declares_task_done(), "{agent:?}: {text:?}");
            }
            for text in ["", "AETHER:TASK_DONE\nSigo trabajando", "Listo AETHER:TASK_DONE", "AETHER:TASK_DONE ",
                " AETHER:TASK_DONE", "> AETHER:TASK_DONE", "`AETHER:TASK_DONE`", "```text\nAETHER:TASK_DONE\n```",
                "~~~text\nAETHER:TASK_DONE", "RAMA LISTA PARA INTEGRAR: no", "SIN CAMBIOS", "RAMA LISTA PARA INTEGRAR: sí, casi"] {
                event.text = Some(text.into());
                assert!(!event.declares_task_done(), "{agent:?}: {text:?}");
            }
        }
    }

    #[test]
    fn roster_work_done_requires_a_trusted_closing_report_and_never_changes_task_done_semantics() {
        let mut event = AgentEvent::new(Agent::Claude, "root", 1, Kind::Message);
        for (text, work_done, task_done) in [
            ("RAMA LISTA PARA INTEGRAR: no — falta validación externa", true, false),
            ("RAMA LISTA PARA INTEGRAR: no — validación remota pendiente", true, false),
            ("RAMA LISTA PARA INTEGRAR: no — faltan pruebas y compilación en otra máquina", true, false),
            ("RAMA LISTA PARA INTEGRAR: no — falta validar en otra máquina", true, false),
            ("RAMA LISTA PARA INTEGRAR: no — pendiente la verificación completa", true, false),
            ("RAMA LISTA PARA INTEGRAR: no — falta integración", false, false),
            ("RAMA LISTA PARA INTEGRAR: no — falló la validación externa", false, false),
            ("RAMA LISTA PARA INTEGRAR: no — falta validación externa y trabajo pendiente", false, false),
            ("RAMA LISTA PARA INTEGRAR: no — falta validación externa y terminar la implementación", false, false),
            ("RAMA LISTA PARA INTEGRAR: no — ¿falta validación externa?", false, false),
            ("RAMA LISTA PARA INTEGRAR: no", false, false),
            ("SIN CAMBIOS — no hubo archivos que modificar", true, false),
            ("SIN CAMBIOS", false, false),
            ("SIN CAMBIOS — bloqueado por falta de acceso", false, false),
            ("Informe\nSIN CAMBIOS — sin modificaciones necesarias", true, false),
            ("AETHER:TASK_DONE", true, true),
            ("RAMA LISTA PARA INTEGRAR: sí", true, true),
            ("RAMA LISTA PARA INTEGRAR: no — falta validación externa\nSigo trabajando", false, false),
            ("~~~text\nRAMA LISTA PARA INTEGRAR: no — falta validación externa", false, false),
        ] {
            event.text = Some(text.into());
            assert_eq!(event.declares_roster_work_done(), work_done, "{text:?}");
            assert_eq!(event.declares_task_done(), task_done, "{text:?}");
        }
        event.text = Some("RAMA LISTA PARA INTEGRAR: no — falta validación externa".into());
        event.asks = true;
        assert!(!event.declares_roster_work_done(), "a question is not a completed report");
        event.asks = false;
        event.text = Some("¿Debo validar externamente?\nRAMA LISTA PARA INTEGRAR: no — falta validación externa".into());
        assert!(!event.declares_roster_work_done(), "a question in the report is not a completed report");
    }

    #[test]
    fn declares_task_done_rejects_non_assistant_child_and_unreliable_events() {
        let mut event = AgentEvent::new(Agent::Codex, "root", 1, Kind::Message);
        assert!(!event.declares_task_done(), "capture off");
        event.detail = Some("AETHER:TASK_DONE".into());
        assert!(!event.declares_task_done(), "detail is not assistant text");
        event.text = Some("AETHER:TASK_DONE".into());
        for kind in [Kind::Prompt, Kind::ToolEnd, Kind::Reasoning, Kind::TurnEnd, Kind::SessionEnd, Kind::SubagentEnd, Kind::Observation] {
            assert!(!AgentEvent { kind, ..event.clone() }.declares_task_done(), "{kind:?}");
        }
        for child in [AgentEvent { actor: Some("Explore".into()), ..event.clone() },
            AgentEvent { actor_id: Some("child".into()), ..event.clone() },
            AgentEvent { parent_session_id: Some("parent".into()), ..event.clone() },
            AgentEvent { tool: Some("shell".into()), ..event.clone() },
            AgentEvent { asks: true, ..event.clone() }] {
            assert!(!child.declares_task_done(), "{child:?}");
        }
        event.text = Some(format!("{}\nAETHER:TASK_DONE", "x".repeat(3_982)));
        assert!(event.declares_task_done());
        event.text = Some(format!("{}\nAETHER:TASK_DONE", "x".repeat(3_983)));
        assert!(!event.declares_task_done(), "could be a silently clipped Codex prefix");
    }

    #[test]
    fn confidence_is_omitted_when_absent_and_named_on_the_wire_when_set() {
        let mut e = AgentEvent::new(Agent::Codex, "s", 1, Kind::PermissionRequest);
        assert!(serde_json::to_value(&e).unwrap().get("confidence").is_none());
        e.confidence = Some(Confidence::InferredPty);
        assert_eq!(serde_json::to_value(&e).unwrap()["confidence"], "inferred_pty");
        e.confidence = Some(Confidence::Native);
        assert_eq!(serde_json::to_value(&e).unwrap()["confidence"], "native");
    }

    #[test]
    fn optional_parent_metadata_preserves_legacy_wire_events() {
        let native = AgentEvent::new(Agent::Claude, "native", 1, Kind::Prompt);
        let legacy = serde_json::to_value(&native).unwrap();
        assert!(legacy.get("parentSessionId").is_none());
        assert_eq!(serde_json::from_value::<AgentEvent>(legacy.clone()).unwrap(), native);
        let mut linked = legacy;
        linked["parentSessionId"] = serde_json::json!("caller");
        let linked: AgentEvent = serde_json::from_value(linked).unwrap();
        assert_eq!(linked.parent_session_id.as_deref(), Some("caller"));
        assert_eq!(serde_json::to_value(linked).unwrap()["parentSessionId"], "caller");
        let codex = AgentEvent::new(Agent::Codex, "native", 1, Kind::Prompt);
        assert!(serde_json::to_value(codex).unwrap().get("parentSessionId").is_none());
    }

    #[test]
    fn deepseek_serializes_as_a_lowercase_wire_id() {
        assert_eq!(serde_json::to_value(Agent::Deepseek).unwrap(), "deepseek");
        assert_eq!(serde_json::from_value::<Agent>(serde_json::json!("deepseek")).unwrap(), Agent::Deepseek);
        for (agent, id) in [(Agent::Claude, "claude"), (Agent::Codex, "codex"), (Agent::Opencode, "opencode"), (Agent::Agy, "agy")] {
            assert_eq!(serde_json::to_value(agent).unwrap(), id);
        }
    }

    #[test]
    fn reasoning_serializes_as_a_lowercase_wire_kind() {
        assert_eq!(serde_json::to_value(Kind::Reasoning).unwrap(), "reasoning");
        assert_eq!(serde_json::from_value::<Kind>(serde_json::json!("reasoning")).unwrap(), Kind::Reasoning);
    }

    #[test]
    fn reasoning_pulse_is_one_masked_bounded_line_or_nothing() {
        assert_eq!(reasoning_pulse("  \n\t "), None);
        assert_eq!(reasoning_pulse("**Plan**\n\nread   the\tfile").as_deref(), Some("Plan read the file"));
        let masked = reasoning_pulse("use sk-ant-api03-AbCdEf0123456789AbCdEf0123456789 now").unwrap();
        assert!(!masked.contains("AbCdEf0123456789"), "{masked}");
        let long = reasoning_pulse(&"palabra ".repeat(200)).unwrap();
        assert!(long.chars().count() <= MAX_PULSE_CHARS && long.ends_with('…'), "{long}");
        assert_eq!(reasoning_pulse(&"é".repeat(MAX_PULSE_CHARS)).unwrap().chars().count(), MAX_PULSE_CHARS);
    }

    #[test]
    fn a_message_asks_the_user_only_when_it_ends_with_a_question_or_its_options() {
        for asks in [
            "Revisé el módulo. ¿Quieres que también actualice los tests?",
            "Which one do you prefer?\n\n1. Keep the cache\n2. Drop it",
            "¿Cuál camino tomo?\n- **A)** rápido\n- **B)** seguro",
            "Should I proceed?**",
            "¿Lo hago así?\n\n| opción | costo |\n|---|---|\n| A | 1 |",
            "¿Seguimos？",
        ] {
            assert!(asks_user(asks), "{asks}");
        }
        for done in [
            "",
            "Listo: los 12 tests pasan.",
            "¿Por qué fallaba? Porque el parser cortaba la línea. Ya está corregido.",
            "Why did it fail?\n\nThe cache was stale; I cleared it and the build passes.",
            "```rust\nlet x = a?;\n```\nDone.",
        ] {
            assert!(!asks_user(done), "{done}");
        }
    }

    #[test]
    fn question_tools_are_known_by_their_bare_name_on_every_harness() {
        for tool in ["AskUserQuestion", "ExitPlanMode", "request_user_input", "mcp__pi:ask_user", "ask_user_question"] {
            assert!(asks_with_tool(tool), "{tool}");
        }
        for tool in ["Bash", "Agent", "Task", "user_input_log", "ask"] {
            assert!(!asks_with_tool(tool), "{tool}");
        }
    }

    #[test]
    fn asks_is_omitted_when_false_and_named_on_the_wire_when_set() {
        let mut e = AgentEvent::new(Agent::Claude, "s", 1, Kind::Message);
        assert!(serde_json::to_value(&e).unwrap().get("asks").is_none());
        e.asks = true;
        let wire = serde_json::to_value(&e).unwrap();
        assert_eq!(wire["asks"], true);
        assert!(serde_json::from_value::<AgentEvent>(wire).unwrap().asks);
    }

    #[test]
    fn agent_ids_lose_the_agent_prefix() {
        assert_eq!(normalize_agent_id("agent-a97c72"), "a97c72");
        assert_eq!(normalize_agent_id("a97c72"), "a97c72");
        assert_eq!(normalize_agent_id(""), "");
    }

    #[test]
    fn legacy_event_json_without_confidence_reads_and_writes_back_identically() {
        let legacy = r#"{"id":"x","agent":"claude","sessionId":"s","ts":1,"kind":"permission.request"}"#;
        let e: AgentEvent = serde_json::from_str(legacy).unwrap();
        assert_eq!(e.confidence, None);
        assert_eq!(serde_json::to_string(&e).unwrap(), legacy);
        let r: AgentEvent = serde_json::from_str(&legacy.replace("permission.request", "permission.resolved")).unwrap();
        assert_eq!(r.kind, Kind::PermissionResolved);
    }
}
