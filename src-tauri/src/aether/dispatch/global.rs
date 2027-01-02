//! Global multi-agent actions (`message_agent` / `stop_agent` with `target: "all"` or `targets: [...]`):
//! resolves real hosted terminals, filters out internal integrator terminals, ended agents, unwritable
//! consoles and waiting-for-answer agents (unless explicitly opted in), asks for ONE aggregated user
//! confirmation, enforces rate limits and danger policies, and executes per target with full audit and
//! owner/prompt rechecks returning a per-agent breakdown.
use std::collections::{HashMap, HashSet};

use crate::aether::protocol::Call;
use crate::aether::refusal::{bare, Because};
use crate::aether::stages::Stage;
use crate::aether::{Aether, ConfirmPart, Op, ToolOutcome, PROMPT_CHARS};
use crate::assistant::actions::{clean_message, launch, targets, Target, Terminals, Typing, ACTION_WRITE};
use crate::assistant::policy::{self, Danger};
use crate::assistant::{clean, redact, session_rows, waiting_sessions};
use crate::terminal::protocol::{ExpectedOwner, SessionInfo};

pub(in crate::aether) const AUDIT_MESSAGE: &str = "aether_message_agents";
pub(in crate::aether) const AUDIT_STOP: &str = "aether_stop_agents";

/// Maximum number of global actions permitted within [`GLOBAL_WINDOW_MS`].
pub(in crate::aether) const MAX_GLOBAL_OPS_PER_WINDOW: usize = 6;
/// Sliding rate-limit window for confirmed global actions.
pub(in crate::aether) const GLOBAL_WINDOW_MS: u64 = 60_000;
/// Upper bound on recipients in a single global batch.
pub(in crate::aether) const MAX_GLOBAL_TARGETS: usize = crate::assistant::actions::MAX_TERMINAL_TARGETS;
/// Maximum payload length for `term_write` (matches `assistant::actions::MAX_PAYLOAD_CHARS`).
const MAX_PAYLOAD_CHARS: usize = 2_000;

/// Returns true when a `target` string requests all live hosted agents.
pub(in crate::aether) fn is_global_selector(raw: &str) -> bool {
    matches!(raw.trim().to_ascii_lowercase().as_str(), "all" | "todos" | "*")
}

/// Parsed targeting mode for an agent action call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::aether) enum TargetScope {
    Single,
    All,
    List(Vec<String>),
}

/// Parses `target` / `mission` / `targets` from a tool call.
/// Returns `Ok(TargetScope::Single)` for ordinary single-target calls so existing behavior stays untouched.
pub(in crate::aether) fn parse_scope(call: &Call) -> Result<TargetScope, String> {
    let single = [call.text("target"), call.text("mission")]
        .into_iter()
        .find(|t| !t.trim().is_empty())
        .unwrap_or_default();
    if let Some(value) = call.args.get("targets").filter(|v| !v.is_null()) {
        if !single.trim().is_empty() {
            return Err("usa target o targets, no ambos".into());
        }
        let arr = value.as_array().ok_or_else(|| "targets debe ser una lista de destinos reales".to_owned())?;
        let mut items = Vec::with_capacity(arr.len());
        for entry in arr {
            let s = entry.as_str().map(str::trim).unwrap_or("");
            if s.is_empty() {
                return Err("cada entrada de targets debe ser un destino no vacío (t-..., id de terminal o misión)".into());
            }
            if is_global_selector(s) {
                return Err("para todos los agentes usa target:\"all\" en lugar de mezclarlo en targets".into());
            }
            items.push(s.to_owned());
        }
        if items.is_empty() {
            return Err("falta indicar al menos un agente en targets; usa target:\"all\" para todos los agentes vivos".into());
        }
        return Ok(TargetScope::List(items));
    }
    if is_global_selector(&single) {
        return Ok(TargetScope::All);
    }
    Ok(TargetScope::Single)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::aether) enum GlobalKind {
    Message { payload: String, include_waiting: bool },
    Stop,
}

#[derive(Clone, Debug)]
pub(in crate::aether) struct PlannedTarget {
    pub reference: String,
    pub hosted_id: String,
    pub label: String,
    pub owner: Option<ExpectedOwner>,
}

#[derive(Clone, Debug)]
pub(in crate::aether) struct SkippedTarget {
    pub label: String,
    pub reason: String,
    pub waiting: bool,
}

#[derive(Clone, Debug)]
pub(in crate::aether) struct GlobalAgentsOp {
    pub kind: GlobalKind,
    pub recipients: Vec<PlannedTarget>,
    pub skipped: Vec<SkippedTarget>,
    /// True only when initiated from a user-typed slash command (`run_direct`), never from tool JSON.
    pub typed: bool,
}

impl GlobalAgentsOp {
    pub(in crate::aether) fn kind(&self) -> &'static str {
        match self.kind {
            GlobalKind::Message { .. } => AUDIT_MESSAGE,
            GlobalKind::Stop => AUDIT_STOP,
        }
    }

    pub(in crate::aether) fn target(&self) -> String {
        let refs: Vec<&str> = self.recipients.iter().map(|r| r.reference.as_str()).collect();
        clean(&format!("{} agentes: {}", self.recipients.len(), refs.join(", ")), 300)
    }

    pub(in crate::aether) fn audit_payload(&self) -> String {
        match &self.kind {
            GlobalKind::Message { payload, .. } => redact(payload).chars().take(500).collect(),
            GlobalKind::Stop => String::new(),
        }
    }

    pub(in crate::aether) fn summary(&self) -> String {
        format!("{}: {}{}", self.intent(), short_recipient_list(&self.recipients), self.omitted_summary())
    }

    /// The standalone summary previews names; the card already has the complete recipient list just below this line.
    fn intent(&self) -> String {
        let count = self.recipients.len();
        let plural = if count == 1 { "" } else { "s" };
        match &self.kind {
            GlobalKind::Message { .. } => format!("enviar este mensaje a {count} agente{plural}"),
            GlobalKind::Stop => format!("detener {count} agente{plural} y todo lo que iniciaron"),
        }
    }

    fn omitted_summary(&self) -> String {
        if self.skipped.is_empty() { String::new() }
        else { format!(" ({} omitido{})", self.skipped.len(), if self.skipped.len() == 1 { "" } else { "s" }) }
    }

    pub(in crate::aether) fn parts(&self) -> Vec<ConfirmPart> {
        let mut parts = vec![ConfirmPart::action(format!("{}{}", self.intent(), self.omitted_summary()))];
        let recipient_lines = self.recipients.iter()
            .map(|r| format!("- {}", r.label))
            .collect::<Vec<_>>()
            .join("\n");
        parts.push(ConfirmPart::data(format!("Destinatarios ({})", self.recipients.len()), recipient_lines));
        if let GlobalKind::Message { payload, include_waiting } = &self.kind {
            let label = if *include_waiting {
                "Mensaje para los agentes (incluye agentes esperando respuesta)"
            } else {
                "Mensaje para los agentes"
            };
            parts.push(ConfirmPart::prompt(label, clean(payload, PROMPT_CHARS)));
        }
        if !self.skipped.is_empty() {
            let skipped_lines = self.skipped.iter()
                .map(|s| format!("- {}: {}", s.label, s.reason))
                .collect::<Vec<_>>()
                .join("\n");
            parts.push(ConfirmPart::data(format!("Omitidos ({})", self.skipped.len()), skipped_lines));
        }
        parts
    }
}

fn short_recipient_list(recipients: &[PlannedTarget]) -> String {
    const MAX_SHOWN: usize = 6;
    let shown: Vec<&str> = recipients.iter().take(MAX_SHOWN).map(|r| r.label.as_str()).collect();
    if recipients.len() > MAX_SHOWN {
        format!("{} y {} más", shown.join(", "), recipients.len() - MAX_SHOWN)
    } else {
        shown.join(", ")
    }
}

fn base_name(p: &str) -> &str {
    p.rsplit(['/', '\\']).find(|s| !s.is_empty()).unwrap_or(p)
}

fn target_label(s: &SessionInfo, active: Option<&Target>) -> String {
    let agent = active.map(|t| t.agent.as_str()).unwrap_or(s.program.as_str());
    let cwd = active.map(|t| t.cwd.as_str()).unwrap_or(s.cwd.as_str());
    format!("{} · {} (t-{})", clean(agent, 30), clean(base_name(cwd), 60), s.id)
}

fn include_waiting_flag(call: &Call) -> bool {
    call.args.get("include_waiting")
        .or_else(|| call.args.get("includeWaiting"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

fn waiting_state_map(events: &[crate::model::AgentEvent]) -> HashMap<String, &'static str> {
    session_rows(events)
        .into_iter()
        .filter(|r| matches!(r.state, "waiting-permission" | "waiting-answer"))
        .map(|r| (r.id, r.state))
        .collect()
}

/// Minimum terminal silence before heuristic PTY prompt detection can block a follow-up message.
/// Aligned with `first_task::BUSY_IDLE_MS`: a terminal actively streaming output is working, not frozen on a modal.
pub(super) const MIN_PROMPT_IDLE_MS: u64 = 700;

pub(super) fn terminal_still(session: &SessionInfo) -> bool {
    session.idle_ms.is_none_or(|ms| ms >= MIN_PROMPT_IDLE_MS)
}

fn waiting_reason(
    session: &SessionInfo,
    owner: Option<&ExpectedOwner>,
    waiting_perm: &[String],
    waiting_rows: &HashMap<String, &'static str>,
    term: &dyn Terminals,
) -> Option<String> {
    let session_ids = [
        owner.map(|o| o.session_id.as_str()),
        session.linked_session_id.as_deref(),
    ];
    for id in session_ids.into_iter().flatten() {
        if waiting_perm.iter().any(|w| w == id) {
            return Some("esperando permiso del usuario".into());
        }
        if let Some(&state) = waiting_rows.get(id) {
            return Some(match state {
                "waiting-permission" => "esperando permiso del usuario".into(),
                _ => "esperando respuesta a una pregunta".into(),
            });
        }
    }
    if !terminal_still(session) {
        return None;
    }
    let shown = crate::aether::screen_prompt::shown_now(term, session);
    if let Some(question) = crate::aether::screen_prompt::question(crate::aether::first_task::current_input(&session.program, &shown)) {
        return Some(format!("esperando respuesta del usuario ({})", clean(&question, 120)));
    }
    if let Some(prompt) = crate::aether::live_wait::detect(&session.program, &shown) {
        return Some(format!("posible {} pendiente en pantalla", prompt.need.label()));
    }
    // Only an explicit open chat question above an idle composer blocks a broadcast (never startup prose heuristics).
    crate::aether::screen_prompt::open_chat_question(&session.program, &shown)
        .then(|| "esperando permiso o pregunta en pantalla".into())
}

/// The prompt of its own `session` shows now, that a text and its Enter would answer. What it only wrote in its chat is not
/// one: its input is free, and a message to one agent is often the answer to that.
fn own_prompt(session: &SessionInfo, owner: Option<&ExpectedOwner>, waiting_perm: &[String], term: &dyn Terminals) -> Option<String> {
    if owner.is_some_and(|o| waiting_perm.contains(&o.session_id)) { return Some("espera un permiso".into()); }
    if !terminal_still(session) { return None; }
    let shown = crate::aether::screen_prompt::shown_now(term, session);
    let input = crate::aether::first_task::current_input(&session.program, &shown);
    if let Some(question) = crate::aether::screen_prompt::question(input) { return Some(format!("pregunta «{}»", clean(&question, 120))); }
    if let Some(prompt) = crate::aether::live_wait::detect(&session.program, &shown) { return Some(format!("espera {}", prompt.need.label())); }
    None
}

impl Aether {
    /// The turn to type a message into the agent `reference` (`t-…`), kept until its Enter: what the user types beside the
    /// turn and what the turn writes never meet in one input. `Err`: why nothing may be typed now.
    pub(in crate::aether) fn typing_to(&self, reference: &str) -> Result<Typing<'_>, String> {
        let typing = self.assistant.typing(reference)
            .ok_or_else(|| Because::State.says(&format!("todavía estoy escribiendo otro mensaje en {reference}; no escribí este. Vuelve a enviarlo en unos segundos")))?;
        // The user may have stopped the turn while it waited.
        if self.cut_short() { return Err(Because::State.says("detuviste el turno antes de enviarlo")); }
        Ok(typing)
    }

    /// The user stopped the turn that does this. A command they typed beside a turn is none of it.
    fn cut_short(&self) -> bool {
        self.direct_chat() && !crate::aether::request_policy::beside() && self.stop.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// `typing_to` one agent, which shows no prompt of its own now.
    pub(in crate::aether) fn may_type(&self, reference: &str) -> Result<Typing<'_>, String> {
        let typing = self.typing_to(reference)?;
        match self.prompt_in_the_way(reference) { Some(why) => Err(why), None => Ok(typing) }
    }

    /// Why nothing may be typed now into the agent `reference` (`t-…`): it shows a prompt of its own. Read just before writing.
    fn prompt_in_the_way(&self, reference: &str) -> Option<String> {
        let term = self.assistant.terminals()?;
        let list = term.list().ok()?;
        let session = list.iter().find(|s| reference.strip_prefix("t-") == Some(s.id.as_str()) && s.alive)?;
        let target = targets(std::slice::from_ref(session)).into_iter().next();
        let why = own_prompt(session, target.as_ref().and_then(|t| t.owner.as_ref()), &waiting_sessions(&self.assistant.events_arc()), &*term)?;
        Some(Because::State.says(&format!(
            "{} {why}; no escribí nada, porque mi texto lo contestaría. Respóndelo en su terminal (/open {reference}), o con /approve o /deny si es un permiso, y vuelvo a enviarlo",
            target_label(session, target.as_ref()))))
    }

    pub(in crate::aether) fn plan_global_message(&self, call: &Call, scope: TargetScope, typed: bool) -> ToolOutcome {
        let payload = clean_message(&call.text("text"));
        if payload.is_empty() {
            return self.refuse("message_agent", "El mensaje a enviar está vacío");
        }
        if payload.starts_with('!') {
            return self.refuse("message_agent", "Un mensaje que empieza con ! ejecutaría un comando de shell; no se permite");
        }
        if payload.chars().count() > MAX_PAYLOAD_CHARS {
            return self.refuse("message_agent", "El mensaje a enviar es demasiado largo");
        }
        let danger = match policy::danger(&payload) {
            Danger::Deny(why) => {
                let audit_scope = match &scope {
                    TargetScope::All => "all".to_owned(),
                    TargetScope::List(items) => items.join(", "),
                    TargetScope::Single => "single".to_owned(),
                };
                self.assistant.record_blocked_action(ACTION_WRITE, &audit_scope, &payload);
                return self.refuse("message_agent", &format!("Bloqueado por seguridad: {why}"));
            }
            Danger::Max(reasons) => reasons,
            Danger::None => Vec::new(),
        };
        let include_waiting = include_waiting_flag(call);
        self.plan_global_action("message_agent", GlobalKind::Message { payload, include_waiting }, scope, danger, typed)
    }

    pub(in crate::aether) fn plan_global_stop(&self, _call: &Call, scope: TargetScope, typed: bool) -> ToolOutcome {
        self.plan_global_action("stop_agent", GlobalKind::Stop, scope, Vec::new(), typed)
    }

    fn check_global_rate_limit(&self) -> Result<(), String> {
        let now = crate::collector::now_ms();
        let mut log = self.global_ops.lock().unwrap();
        log.retain(|t| now.saturating_sub(*t) < GLOBAL_WINDOW_MS);
        if log.len() >= MAX_GLOBAL_OPS_PER_WINDOW {
            return Err(format!(
                "límite de tasa alcanzado: máximo {MAX_GLOBAL_OPS_PER_WINDOW} acciones globales por minuto; espera unos segundos antes de volver a intentarlo"
            ));
        }
        Ok(())
    }

    fn record_global_op_slot(&self) {
        let now = crate::collector::now_ms();
        let mut log = self.global_ops.lock().unwrap();
        log.retain(|t| now.saturating_sub(*t) < GLOBAL_WINDOW_MS);
        log.push(now);
    }

    fn resolve_global_candidates(&self, scope: &TargetScope, all_sessions: &[SessionInfo]) -> Result<Vec<SessionInfo>, String> {
        match scope {
            TargetScope::All => {
                let mut visible: Vec<SessionInfo> = all_sessions.iter()
                    .filter(|s| !self.assistant.internal_terminal(s))
                    .cloned()
                    .collect();
                visible.sort_by(|a, b| b.alive.cmp(&a.alive).then_with(|| a.started_ms.cmp(&b.started_ms)).then_with(|| a.id.cmp(&b.id)));
                Ok(visible)
            }
            TargetScope::List(raws) => {
                let missions = self.missions.lock().unwrap().clone();
                let mut seen = HashSet::new();
                let mut selected = Vec::new();
                for raw in raws {
                    let trimmed = raw.trim();
                    let stripped = trimmed.strip_prefix("t-").unwrap_or(trimmed);
                    if all_sessions.iter().any(|s| s.id == stripped && self.assistant.internal_terminal(s)) {
                        return Err("esa terminal pertenece a un integrador de Aether; consulta /integrador".into());
                    }
                    let found = all_sessions.iter().find(|s| s.id == stripped)
                        .or_else(|| {
                            missions.iter().rev()
                                .find(|m| m.request.id == trimmed || m.request.plan.slug == trimmed)
                                .and_then(|m| all_sessions.iter().find(|s| s.id == m.hosted))
                        });
                    let Some(session) = found else {
                        return Err(format!("no encuentro ningún agente «{}»; consúltalos con terminal_agents", clean(trimmed, 40)));
                    };
                    if self.assistant.internal_terminal(session) {
                        return Err("esa terminal pertenece a un integrador de Aether; consulta /integrador".into());
                    }
                    if seen.insert(session.id.clone()) {
                        selected.push(session.clone());
                    }
                }
                Ok(selected)
            }
            TargetScope::Single => unreachable!("single scope handled before global planner"),
        }
    }

    fn plan_global_action(&self, tool: &str, kind: GlobalKind, scope: TargetScope, danger: Vec<String>, typed: bool) -> ToolOutcome {
        if let Err(why) = self.check_global_rate_limit() {
            return self.refuse(tool, &why);
        }
        let Some(term) = self.assistant.terminals() else {
            return self.refuse(tool, "Las acciones no están disponibles: no hay conexión con las terminales de Radar");
        };
        if self.assistant.memory().is_none() {
            return self.refuse(tool, "Las acciones no están disponibles: no hay registro de auditoría");
        }
        let all_sessions = match term.list() {
            Ok(l) => l,
            Err(_) => return self.refuse(tool, "No se pudo consultar las terminales de Radar"),
        };
        let candidates = match self.resolve_global_candidates(&scope, &all_sessions) {
            Ok(c) => c,
            Err(why) => return self.refuse(tool, &why),
        };
        let visible_sessions: Vec<SessionInfo> = all_sessions.iter()
            .filter(|s| !self.assistant.internal_terminal(s))
            .cloned()
            .collect();
        let active_targets = targets(&visible_sessions);
        let events = self.assistant.events();
        let waiting_perm = waiting_sessions(&events);
        let waiting_rows = waiting_state_map(&events);

        let mut recipients = Vec::new();
        let mut skipped = Vec::new();
        for s in &candidates {
            let active = active_targets.iter().find(|t| t.hosted_id == s.id);
            let label = target_label(s, active);
            let reference = format!("t-{}", s.id);
            if !s.alive {
                skipped.push(SkippedTarget { label, reason: "terminado".into(), waiting: false });
                continue;
            }
            let Some(active) = active else {
                skipped.push(SkippedTarget { label, reason: "identificador de terminal no válido".into(), waiting: false });
                continue;
            };
            match &kind {
                GlobalKind::Message { include_waiting, .. } => {
                    let Some(owner) = active.owner.clone() else {
                        skipped.push(SkippedTarget { label, reason: "sin agente identificado al que escribir".into(), waiting: false });
                        continue;
                    };
                    if !*include_waiting {
                        if let Some(why) = waiting_reason(s, Some(&owner), &waiting_perm, &waiting_rows, &*term) {
                            skipped.push(SkippedTarget { label, reason: why, waiting: true });
                            continue;
                        }
                    }
                    recipients.push(PlannedTarget { reference, hosted_id: s.id.clone(), label, owner: Some(owner) });
                }
                GlobalKind::Stop => {
                    recipients.push(PlannedTarget { reference, hosted_id: s.id.clone(), label, owner: active.owner.clone() });
                }
            }
        }

        if recipients.len() > MAX_GLOBAL_TARGETS {
            return self.refuse(
                tool,
                &format!("hay demasiados agentes activos ({}, máximo {MAX_GLOBAL_TARGETS} por acción global); indica un subconjunto en targets", recipients.len()),
            );
        }

        if recipients.is_empty() {
            let head = match &kind {
                GlobalKind::Message { .. } => "No hay ningún agente activo al que se pueda enviar el mensaje.",
                GlobalKind::Stop => "No hay ningún agente activo que detener.",
            };
            let mut msg = head.to_owned();
            if !skipped.is_empty() {
                msg.push_str("\nOmitidos:\n");
                for s in &skipped {
                    msg.push_str(&format!("- {}: {}\n", s.label, s.reason));
                }
                if skipped.iter().any(|s| s.waiting) {
                    msg.push_str("Si quieres incluir a los agentes que esperan una respuesta, indícalo explícitamente (include_waiting: true).");
                }
            }
            return self.refuse(tool, msg.trim());
        }

        self.ask_op(Op::GlobalAgents(Box::new(GlobalAgentsOp { kind, recipients, skipped, typed })), danger)
    }

    pub(in crate::aether) fn execute_global_agents(&self, op: &GlobalAgentsOp) -> Result<String, String> {
        self.check_global_rate_limit()?;
        let Some(term) = self.assistant.terminals() else {
            return Err("no hay conexión con las terminales de Radar".into());
        };
        let list = term.list().map_err(|_| "no se pudo consultar las terminales de Radar".to_owned())?;
        let visible: Vec<SessionInfo> = list.iter().filter(|s| !self.assistant.internal_terminal(s)).cloned().collect();
        let live_targets = targets(&visible);

        self.record_global_op_slot();

        let mut delivered: Vec<(String, String)> = Vec::new();
        let mut skipped: Vec<(String, String)> = op.skipped.iter()
            .map(|s| (s.label.clone(), s.reason.clone()))
            .collect();
        let mut failed: Vec<(String, String)> = Vec::new();
        // How many of them bring the model back when they answer.
        let mut awaited = 0;

        for (i, planned) in op.recipients.iter().enumerate() {
            if self.cut_short() {
                skipped.push((planned.label.clone(), "detuviste el turno antes".into()));
                continue;
            }
            let current_session = list.iter().find(|s| s.id == planned.hosted_id);
            // By its program and its folder, which is how the user tells them apart; its terminal is in the report.
            let turn = |stops| self.stage(Stage::Agent {
                label: current_session.map_or_else(|| clean(&planned.label, 60), |s| format!("{} en {}", clean(launch::label(&s.program), 30), clean(base_name(&s.cwd), 40))),
                stops, nth: i + 1, of: op.recipients.len(),
            });
            if current_session.is_some_and(|s| self.assistant.internal_terminal(s)) {
                skipped.push((planned.label.clone(), "terminal interna de integrador de Aether".into()));
                continue;
            }
            let current_target = live_targets.iter().find(|t| t.hosted_id == planned.hosted_id);
            match &op.kind {
                GlobalKind::Message { payload, include_waiting } => {
                    let Some(expected_owner) = planned.owner.as_ref() else {
                        failed.push((planned.label.clone(), "sin agente identificado al que escribir".into()));
                        continue;
                    };
                    let (Some(session), Some(target)) = (current_session, current_target) else {
                        failed.push((planned.label.clone(), "la terminal terminó antes de enviar; no se envió nada".into()));
                        continue;
                    };
                    if target.owner.as_ref() != Some(expected_owner) {
                        failed.push((planned.label.clone(), "la terminal ya no pertenece a ese agente; no se envió nada".into()));
                        continue;
                    }
                    let _typing = match self.typing_to(&target.reference) {
                        Ok(typing) => typing,
                        Err(why) => { skipped.push((planned.label.clone(), bare(&why).to_owned())); continue; }
                    };
                    if !*include_waiting {
                        let events = self.assistant.events();
                        let waiting_perm = waiting_sessions(&events);
                        let waiting_rows = waiting_state_map(&events);
                        if let Some(why) = waiting_reason(session, Some(expected_owner), &waiting_perm, &waiting_rows, &*term) {
                            skipped.push((planned.label.clone(), format!("empezó a esperar antes de enviar: {why}")));
                            continue;
                        }
                    }
                    turn(false);
                    let sent_ms = crate::collector::now_ms();
                    let approved = !crate::aether::request_policy::executing_request();
                    match self.assistant.execute_approved_global_write(target, expected_owner, payload, approved) {
                        Ok(_) => {
                            delivered.push((planned.label.clone(), "entregado".into()));
                            awaited += usize::from(self.await_answer(self.origin(), &planned.hosted_id, sent_ms).is_some());
                        }
                        Err(e) => failed.push((planned.label.clone(), clean(&e.message, 160))),
                    }
                }
                GlobalKind::Stop => {
                    let Some(target) = current_target else {
                        failed.push((planned.label.clone(), "la terminal ya terminó o no está activa".into()));
                        continue;
                    };
                    if target.owner != planned.owner {
                        failed.push((planned.label.clone(), "la terminal ya no es la misma; no se detuvo nada".into()));
                        continue;
                    }
                    turn(true);
                    let result = self.execute_global_stop_target(target, planned.owner.as_ref());
                    match result {
                        Ok(()) => delivered.push((planned.label.clone(), "detenido".into())),
                        Err(why) => failed.push((planned.label.clone(), clean(&why, 160))),
                    }
                }
            }
        }

        let mut report = format_global_report(&op.kind, &delivered, &skipped, &failed);
        if awaited > 0 {
            let whose = if awaited == delivered.len() { "sus respuestas".to_owned() } else { format!("la respuesta de {awaited} de ellos") };
            report.push_str(&format!("\nEspero {whose} y sigo aquí en cuanto lleguen."));
        }
        if delivered.is_empty() && !failed.is_empty() {
            Err(report)
        } else {
            Ok(report)
        }
    }

    fn execute_global_stop_target(&self, target: &Target, owner: Option<&ExpectedOwner>) -> Result<(), String> {
        let hosted = target.hosted_id.as_str();
        let is_mission = self.missions.lock().unwrap().iter().any(|m| m.hosted == hosted);
        let execute = || {
            let done = self.assistant.execute_approved_global_kill(target, owner);
            if done.is_ok() { self.leave_agent(hosted); }
            done
        };
        if !is_mission { return execute().map(|_| ()).map_err(|e| e.message); }
        let mut stops = self.mission_stops.lock().unwrap();
        let inserted = stops.insert(hosted.to_owned());
        match execute() {
            Ok(_) => {
                if let Some(m) = self.missions.lock().unwrap().iter_mut().find(|m| m.hosted == hosted && m.settled.is_some()) {
                    m.settled = Some(super::watch::STOPPED_BY_USER.to_owned());
                    stops.remove(hosted);
                }
                Ok(())
            }
            Err(e) => {
                if inserted { stops.remove(hosted); }
                Err(e.message)
            }
        }
    }
}

fn format_global_report(
    kind: &GlobalKind,
    delivered: &[(String, String)],
    skipped: &[(String, String)],
    failed: &[(String, String)],
) -> String {
    let (action_title, ok_word_s, ok_word_p) = match kind {
        GlobalKind::Message { .. } => ("Difusión completada", "entregado", "entregados"),
        GlobalKind::Stop => ("Detención global completada", "detenido", "detenidos"),
    };
    let ok_label = if delivered.len() == 1 { ok_word_s } else { ok_word_p };
    let skip_label = if skipped.len() == 1 { "omitido" } else { "omitidos" };
    let fail_label = if failed.len() == 1 { "fallido" } else { "fallidos" };
    let mut lines = vec![format!(
        "{action_title}: {} {ok_label}, {} {skip_label}, {} {fail_label}.",
        delivered.len(),
        skipped.len(),
        failed.len(),
    )];
    for (label, status) in delivered {
        lines.push(format!("- {label}: {status}"));
    }
    for (label, reason) in skipped {
        lines.push(format!("- {label}: omitido ({reason})"));
    }
    for (label, reason) in failed {
        lines.push(format!("- {label}: fallido ({reason})"));
    }
    lines.join("\n")
}
