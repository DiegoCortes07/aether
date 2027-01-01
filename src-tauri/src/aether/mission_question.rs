//! A mission follow-up is a confirmed one-agent operation, not a general delegation.
use super::{Aether, ConfirmPart, Op, ToolOutcome, READ_ONLY_REFUSAL};
use super::dispatch::tools::Mission;
use super::protocol::Call;
use crate::assistant::{actions::{clean_message, targets, Target}, clean, norm, policy::{danger, Danger}};
use crate::session_timeline::Timeline;
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;

pub(super) const ASK: &str = "ask_mission_agent";
pub(super) const READ: &str = "mission_followups";
pub(super) const PREFIX: &str = "[Aether: pregunta posterior de la misión ";

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Exchange {
    mission: String,
    session: String,
    source: String,
    reference: String,
}

impl Exchange {
    fn marker(&self) -> String { format!("{PREFIX}{}] ({})", self.mission, self.reference) }
}

#[derive(Clone, Debug)]
pub(super) struct Question {
    exchange: Exchange,
    target: Target,
    message: String,
    text: String,
}

impl Question {
    pub(super) fn target(&self) -> String { self.target.reference.clone() }
    pub(super) fn summary(&self) -> String {
        format!("preguntar al agente de la misión {} ({}): «{}»", self.exchange.mission, self.target.reference, self.text)
    }
    pub(super) fn parts(&self) -> Vec<ConfirmPart> {
        vec![ConfirmPart::action(self.summary()), ConfirmPart::data("Mensaje", self.message.clone())]
    }
    pub(super) fn audit_payload(&self) -> String { serde_json::to_string(&self.exchange).expect("exchange contains only strings") }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::aether) struct LaterExplanation {
    kind: &'static str,
    answered_at: String,
    source: String,
    session_id: String,
    entry: usize,
    text: String,
}

/// A recognizable prompt and its wrapped input, never a partial echo or folded paste.
fn composer_matches(rows: &[String], expected: &str) -> bool {
    let visible = |s: &str| s.trim().trim_matches('│').trim().to_owned();
    let Some((at, mut value)) = rows.iter().enumerate().rev().find_map(|(i, row)| {
        visible(row).strip_prefix(['❯', '›', '>']).map(|rest| (i, rest.trim().to_owned()))
    }) else { return false };
    for line in &rows[at + 1..] {
        let line = visible(line);
        if line.is_empty() { continue; }
        if line.chars().all(|c| ('\u{2500}'..='\u{257f}').contains(&c)) { break; }
        if matches!(line.as_str(), "? for shortcuts" | "ctrl+c to exit") { break; }
        if !value.is_empty() { value.push(' '); }
        value.push_str(&line);
    }
    value == expected
}

impl Aether {
    fn exact_question_mission(&self, name: &str) -> Result<Mission, String> {
        let missions = self.missions.lock().unwrap();
        let mut matching = missions.iter().filter(|m| m.request.id == name || m.request.plan.slug == name);
        let m = matching.next().ok_or("no encuentro la misión; usa su id de mission_status")?;
        if matching.next().is_some() { return Err("la misión es ambigua; usa su id de mission_status".into()); }
        Ok(m.clone())
    }

    fn question_target(&self, mission: &Mission) -> Result<Target, String> {
        const UNBOUND: &str = "no hay un único agente activo identificado para esa misión";
        if mission.discarded || self.missions.lock().unwrap().iter().filter(|m| m.hosted == mission.hosted).count() != 1 {
            return Err(UNBOUND.into());
        }
        let host = self.assistant.terminals().ok_or(UNBOUND)?;
        let list = host.list().map_err(|_| UNBOUND)?;
        let mut exact = list.iter().filter(|s| s.id == mission.hosted);
        let s = exact.next().ok_or(UNBOUND)?;
        if exact.next().is_some() || self.assistant.internal_terminal(s) { return Err(UNBOUND.into()); }
        if s.program == crate::terminal::console::PROGRAM_SHELL && s.agents.iter().filter(|a| a.running()).count() != 1 {
            return Err(UNBOUND.into());
        }
        let target = targets(std::slice::from_ref(s)).pop().ok_or(UNBOUND)?;
        let owner = target.owner.as_ref().filter(|o| !o.session_id.starts_with("host:")).ok_or(UNBOUND)?;
        // The terminal is the dispatch binding, not the directory. The worktree is only a consistency check.
        let path = |s: &str| norm(s.trim_start_matches(r"\\?\"));
        if path(&target.cwd) != path(&mission.request.plan.path.to_string_lossy()) ||
            targets(&list).iter().any(|t| t.hosted_id != target.hosted_id && t.owner.as_ref().is_some_and(|o| o.session_id == owner.session_id)) {
            return Err(UNBOUND.into());
        }
        Ok(target)
    }

    pub(super) fn ask_mission_agent(&self, call: &Call) -> ToolOutcome {
        if self.read_only_host() { return self.refuse(ASK, READ_ONLY_REFUSAL); }
        let valid = call.args.as_object().is_some_and(|o| o.len() == 2 && o.values().all(|v| v.is_string()));
        let name = call.text("mission");
        let text = clean_message(&call.text("question"));
        if !valid || name.trim().is_empty() || text.is_empty() || text.chars().count() > 400 || text.contains(PREFIX) {
            return self.refuse(ASK, "indica solo mission (id o slug exacto) y question (1–400 caracteres)");
        }
        let mission = match self.exact_question_mission(name.trim()) { Ok(m) => m, Err(e) => return self.refuse(ASK, &e) };
        let target = match self.question_target(&mission) { Ok(t) => t, Err(e) => return self.refuse(ASK, &e) };
        let session = &target.owner.as_ref().expect("identified owner").session_id;
        let source = match target.agent.as_str() {
            "gentle-shell" | "pi" => "pi",
            "claude" => "claude",
            "codex" => "codex",
            "agy" | "antigravity" => "agy",
            _ => return self.refuse(ASK, "ese agente no tiene una fuente compatible para vincular su respuesta"),
        };
        let exchange = Exchange {
            mission: mission.request.id, session: session.clone(), source: source.into(), reference: format!("{}:{}", crate::collector::now_ms(), &uuid::Uuid::new_v4().simple().to_string()[..8]),
        };
        let message = format!("{} {text}", exchange.marker());
        let warning = match danger(&message) {
            Danger::None => vec![],
            Danger::Max(reasons) => reasons,
            Danger::Deny(why) => return self.refuse(ASK, &format!("Bloqueado por seguridad: {why}")),
        };
        self.ask_op(Op::MissionQuestion(Box::new(Question { exchange, target, message, text })), warning)
    }

    pub(super) fn mission_question_ready(&self, q: &Question) -> Result<(), String> {
        let m = self.exact_question_mission(&q.exchange.mission)?;
        let t = self.question_target(&m)?;
        if t != q.target { return Err("la identidad del agente de la misión cambió; no envié nada".into()); }
        let term = self.assistant.terminals().ok_or("no puedo comprobar el estado del agente")?;
        let screen = term.screen(&t.hosted_id).map(|rows| crate::assistant::actions::echo::drawn_end(&rows).to_vec())
            .or_else(|_| term.tail(&t.hosted_id, super::first_task::SCREEN_LINES))
            .map_err(|_| "no puedo comprobar si el agente espera permiso; no envié nada")?;
        if self.question_waiting(&q.exchange.session)
            || super::first_task::asks_now(&t.agent, &screen) {
            return Err("el agente espera una respuesta o permiso; no envié la pregunta".into());
        }
        if !composer_matches(&screen, "") {
            return Err("no pude verificar una entrada vacía; no escribí la pregunta".into());
        }
        Ok(())
    }

    fn question_waiting(&self, session: &str) -> bool {
        let events = self.assistant.events();
        crate::assistant::waiting_sessions(&events).iter().any(|s| s == session)
            || crate::assistant::session_rows(&events).iter().any(|r| r.id == session && r.state == "waiting-answer")
    }

    pub(super) fn send_mission_question(&self, q: &Question) -> Result<String, String> {
        let _typing = self.typing_to(&q.target.reference).map_err(|why| super::refusal::bare(&why).to_owned())?;
        self.mission_question_ready(q)?;
        if self.stop.load(Ordering::SeqCst) || self.read_only_host() { return Err("confirmación de la pregunta cancelada".into()); }
        let owner = q.target.owner.as_ref().expect("identified owner");
        let term = self.assistant.terminals().ok_or("host no disponible")?;
        let id = &q.target.hosted_id;
        let launch = term.list().map_err(|_| "no puedo identificar al agente")?.into_iter()
            .find(|s| &s.id == id && s.alive).ok_or("la terminal ya no está activa")?;
        let before = term.tail(id, super::first_task::SCREEN_LINES).map_err(|_| "no puedo observar la entrada")?;
        let drawn = term.screen(id).ok();
        if !composer_matches(drawn.as_deref().unwrap_or(&before), "") {
            return Err("no pude verificar una entrada vacía; no escribí la pregunta".into());
        }
        let at = crate::collector::now_ms();
        term.write_guarded(id, q.message.as_bytes(), owner).map_err(|_| "el agente no acepta la pregunta")?;
        let cancelled = || self.stop.load(Ordering::SeqCst) || self.read_only_host() || self.question_waiting(&owner.session_id);
        let exact = || term.screen(id).or_else(|_| term.tail(id, super::first_task::SCREEN_LINES))
            .is_ok_and(|rows| composer_matches(&rows, &q.message));
        let delivery = super::first_task::submit_checked(term.as_ref(), &self.assistant, id, &launch, owner.clone(), &q.message,
            &before, drawn.as_deref(), at, super::first_task::Pace::of(self.task_wait),
            &|s| super::first_task::asks_now(&q.target.agent, s), &cancelled, &mut || {}, &exact);
        if !delivery.sent() { return Err("No pude confirmar el envío de la pregunta; puede quedar texto en la entrada. Revisa la terminal.".into()); }
        let awaited = self.await_answer(self.origin(), id, at).map(|awaited| format!(" {awaited}")).unwrap_or_default();
        Ok(format!("Envié la pregunta al agente de esa misión; aún no consta una respuesta.{awaited}"))
    }

    pub(super) fn mission_followups_tool(&self, call: &Call, budget: usize) -> ToolOutcome {
        let name = call.text("mission");
        let mut ids: Vec<_> = self.assistant.memory().map(|m| m.mission_briefs()).unwrap_or_default().into_iter()
            .filter(|b| b.id == name || b.slug == name).map(|b| b.id).collect();
        if let Ok(mission) = self.exact_question_mission(name.trim()) { ids.push(mission.request.id); }
        ids.sort(); ids.dedup();
        let [id] = ids.as_slice() else { return self.refuse(READ, "no encuentro una misión inequívoca; usa su id"); };
        let mut answers = self.mission_later_explanations(id);
        loop {
            let text = serde_json::to_string(&answers).expect("serializable answers");
            if text.len() <= budget || answers.is_empty() { return ToolOutcome::Result(text); }
            answers.pop();
        }
    }

    /// Newest confirmed questions first. Uses the session saved at send time, not the current terminal owner.
    pub(in crate::aether) fn mission_later_explanations(&self, mission_id: &str) -> Vec<LaterExplanation> {
        let Some(memory) = self.assistant.memory() else { return vec![] };
        memory.confirmed_questions(mission_id).into_iter().filter_map(|(sent, payload)| {
                let exchange: Exchange = serde_json::from_str(&payload).ok()?;
                let id = super::read_progress::bare_session_id(&exchange.session);
                if exchange.source == "pi" {
                    let (timeline, _) = self.transcript_store().timeline(id).ok()?;
                    later(&timeline, sent, &exchange)
                } else {
                    let (timeline, _) = self.native_source_store().timeline(&exchange.source, id, None).ok()?.ok()?;
                    later(&timeline, sent, &exchange)
                }
            }).collect()
    }
}

fn later(timeline: &Timeline, sent: u64, exchange: &Exchange) -> Option<LaterExplanation> {
    let (entry, answered_at, text) = timeline.reply_to_prompt(&exchange.marker(), sent)?;
    Some(LaterExplanation { kind: "explicación posterior", answered_at, source: exchange.source.clone(),
        session_id: exchange.session.clone(), entry, text: clean(text, 360) })
}
