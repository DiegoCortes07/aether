//! A bulk request is a read-only clarification, not an approval to stop a batch.
use super::{parse_answer, Aether, Answer, Op, Pending, ToolOutcome, PLAN_REFUSAL, QUESTION_MS};
use crate::assistant::actions::{targets, Proposal, Target, ACTION_KILL};
use std::sync::atomic::Ordering;
use crate::collector::now_ms;

pub(super) const CHOOSE: &str = "Un «sí» no autoriza detener a todos. Escribe «incluye t-ID» para elegir uno o «no» para cancelar.";
const NO_SCOPE: &str = "No hay una lista de parada pendiente. Pide de nuevo detener a todos los agentes.";
const NO_HOST: &str = "No pude consultar ahora las terminales de Radar. No detuve ninguna terminal.";
const CHANGED: &str = "Esa terminal terminó, cambió de agente o ya no está disponible. Pide una lista nueva. No detuve ninguna terminal.";
pub(super) const CONFIRM_TITLE: &str = "Detener la terminal elegida de la lista";

// The title is assigned by stop_scoped_agent, never read from tool arguments.
pub(super) fn requires_written(proposal: &Proposal) -> bool {
    proposal.action == ACTION_KILL && proposal.title == CONFIRM_TITLE
}

#[derive(Clone, PartialEq, Eq)]
struct Candidate {
    target: Target,
    started_ms: u64,
}

#[derive(Clone)]
pub(super) struct Scope(Vec<Candidate>);

fn bulk_request(text: &str) -> bool {
    let text = text.trim_matches(|c: char| c.is_whitespace() || "¡!¿?.".contains(c)).to_lowercase();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = strip_prefix(&text, &["y ", "and ", "sí, ", "si, ", "yes, "]);
    let text = strip_prefix(text, &["por favor, ", "por favor ", "please "]);
    let text = strip_prefix(text, &["quiero que ", "puedes ", "podrías ", "podrias ", "can you ", "could you "]);
    let text = strip_prefix(text, &["ahora ", "now "]).trim_end_matches([',', ' ']);
    let text = [", por favor", " por favor", ", please", " please"].iter()
        .find_map(|suffix| text.strip_suffix(*suffix)).unwrap_or(text);
    let text = strip_prefix(text, &["también ", "tambien ", "also "]);
    let (verb, object) = text.split_once(' ').unwrap_or((text, ""));
    let pronoun = matches!(verb, "deténlos" | "detenlos" | "deténlas" | "detenlas" | "páralos" | "paralos" | "páralas" | "paralas");
    if !pronoun && !matches!(verb,
        "detén" | "deten" | "detener" | "detenga" | "detengas" | "para" | "pares" | "parar"
        | "cierra" | "cerrar" | "cierres" | "cancela" | "cancelar" | "canceles" | "stop" | "close") {
        return false;
    }
    let object = strip_prefix(object, &["también ", "tambien ", "also "]);
    let object = [" ahora", " también", " tambien", " too", " as well", " now"].iter()
        .find_map(|suffix| object.strip_suffix(*suffix)).unwrap_or(object);
    let object = strip_prefix(object, &["a "]);
    (pronoun && matches!(object, "" | "también" | "tambien")) || matches!(object,
        "todos" | "todas" | "todos los agentes" | "todos los agentes activos" | "todos los agentes en ejecución"
        | "todos los demás" | "todas las demás" | "todas las terminales" | "todas las terminales activas"
        | "all" | "all agents" | "all terminals" | "all of them" | "all running agents" | "all active agents"
        | "all active terminals")
}

fn strip_prefix<'a>(text: &'a str, prefixes: &[&str]) -> &'a str {
    prefixes.iter().find_map(|prefix| text.strip_prefix(*prefix)).unwrap_or(text)
}

// Last observed state of the linked owner, not a prediction based on terminal output or silence.
fn work_status(state: Option<&str>) -> &'static str {
    match state {
        Some("working" | "running-tool") => "sí, según Radar",
        Some("waiting-permission" | "waiting-answer") => "en espera de respuesta, según Radar",
        Some("idle" | "interrupted") => "sin actividad en el último evento de Radar",
        _ => "desconocido",
    }
}

// Host program and console-agent labels are protocol data; arbitrary titles, output, paths and session ids are not used.
fn name(agent: &str) -> &'static str {
    match agent {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "gentle-shell" => "Gentle Shell",
        "opencode" => "OpenCode",
        "agy" => "Antigravity",
        "gemini" => "Gemini",
        _ => "agente sin nombre verificado",
    }
}

impl Aether {
    fn stop_scope_snapshot(&self) -> Result<Scope, &'static str> {
        let host = self.assistant.terminals().ok_or(NO_HOST)?;
        let list = host.list().map_err(|_| NO_HOST)?;
        let memory = self.assistant.memory();
        let hidden = |id: &str| memory.as_ref().is_some_and(|m| m.is_agent_hidden(id));
        let candidates = targets(&list).into_iter().filter_map(|target| {
            let s = list.iter().find(|s| s.id == target.hosted_id)?;
            if target.agent == "console" || self.assistant.internal_terminal(s) || hidden(&target.reference)
                || s.linked_session_id.as_deref().is_some_and(hidden)
                || s.agents.iter().rev().find(|run| run.running()).and_then(|run| run.session_id.as_deref()).is_some_and(hidden)
            {
                return None;
            }
            Some(Candidate { target, started_ms: s.started_ms })
        }).collect::<Vec<_>>();
        // An ambiguous id cannot be carried into a single-target proposal, even when one of its rows is hidden.
        if candidates.iter().any(|c| list.iter().filter(|s| s.id == c.target.hosted_id).take(2).count() != 1) {
            return Err(NO_HOST);
        }
        Ok(Scope(candidates))
    }

    pub(super) fn visible_stop_scope_target(&self, reference: &str) -> bool {
        self.stop_scope_snapshot().is_ok_and(|scope| scope.0.iter().any(|candidate| candidate.target.reference == reference))
    }

    /// Called before ordinary answers and model inference, under the existing chat turn lock.
    pub(super) fn terminal_stop_turn(&self, text: &str, voice: bool, save_transcript: bool) -> Option<String> {
        let text = text.trim();
        let mut words = text.split_whitespace();
        let verb = words.next().unwrap_or_default();
        let target = words.next();
        let inclusion = verb.eq_ignore_ascii_case("incluye") && target.is_some_and(|id| id.starts_with("t-"));
        let finish = |reply: &str| self.finish_turn(reply, save_transcript);
        if bulk_request(text) {
            let reset = self.launch_reset.load(Ordering::SeqCst);
            self.drop_pending();
            self.close_backlog();
            let scope = match self.stop_scope_snapshot() { Ok(scope) => scope, Err(why) => return Some(finish(why)) };
            if scope.0.is_empty() {
                return Some(finish("No encontré agentes activos visibles en las terminales de Radar. No detuve ninguna terminal."));
            }
            let mut reply = String::from("¿A cuál incluyo? No detuve ninguna terminal. Estos son los agentes activos visibles que el host acaba de listar:\n");
            let rows = crate::assistant::session_rows(&self.assistant.events());
            for candidate in &scope.0 {
                let status = candidate.target.owner.as_ref().and_then(|owner| rows.iter().find(|row| {
                    row.id == owner.session_id && row.last_ts >= candidate.started_ms
                })).map(|row| row.state);
                // The host and event store do not attest to the worktree's Git status.
                reply.push_str(&format!("\n- {} — {} (trabajo en curso: {}; cambios sin commitear: desconocidos)",
                    candidate.target.reference, name(&candidate.target.agent), work_status(status)));
            }
            reply.push_str("\n\nLas terminales protegidas, ocultas o sin agente no forman parte de la lista. Escribe «incluye t-ID» para elegir uno; después confirma por escrito su parada. Para elegir otro, pide una lista nueva. Para cancelar, di «no».");
            let mut slot = self.pending.lock().unwrap();
            if self.stop.load(Ordering::SeqCst) || self.launch_reset.load(Ordering::SeqCst) != reset {
                drop(slot);
                return Some(finish("Cancelado. No hice nada."));
            }
            *slot = Some(Pending::Op { op: Op::StopScope(Box::new(scope)), danger: vec![], expires_at: now_ms() + QUESTION_MS });
            drop(slot);
            // Unlike a prose excerpt, the written scope must keep every exact id.
            self.state("hablando");
            self.publish_turn_say(reply.clone(), true, save_transcript);
            return Some(reply);
        }

        let mut slot = self.pending.lock().unwrap();
        let answer = parse_answer(text);
        if let Some(Pending::Action { proposal, expires_at, .. }) = slot.as_ref() {
            if requires_written(proposal) {
                if now_ms() > *expires_at {
                    drop(slot);
                    self.drop_pending();
                    self.close_backlog();
                    return Some(finish(NO_SCOPE));
                }
                if answer != Answer::No && text != "sí" {
                    drop(slot);
                    return Some(finish("Escribe «sí» para confirmar la parada de la terminal elegida o «no» para cancelar. No detuve ninguna terminal."));
                }
                // The ordinary answer path rejects a spoken «sí» and runs the single-use token for written «sí».
                return None;
            }
        }
        let Some(Pending::Op { op: Op::StopScope(scope), expires_at, .. }) = slot.as_ref() else {
            return inclusion.then(|| {
                drop(slot);
                self.drop_pending();
                self.close_backlog();
                finish(NO_SCOPE)
            });
        };
        if now_ms() > *expires_at {
            drop(slot);
            self.drop_pending();
            return Some(finish(NO_SCOPE));
        }
        if answer == Answer::No {
            drop(slot);
            self.drop_pending();
            return Some(finish("Cancelado. No hice nada."));
        }
        if matches!(answer, Answer::Yes | Answer::Phrase) {
            drop(slot);
            return Some(finish(CHOOSE));
        }
        if !verb.eq_ignore_ascii_case("incluye") {
            // Ambiguous replies such as «todas» must not fall through to a model that could propose stops.
            drop(slot);
            return Some(finish(CHOOSE));
        }
        if voice || words.next().is_some() || !inclusion {
            drop(slot);
            return Some(finish("Escribe «incluye t-ID» con el teclado. No detuve ninguna terminal."));
        }
        let Some(chosen) = scope.0.iter().find(|c| Some(c.target.reference.as_str()) == target) else {
            drop(slot);
            return Some(finish("Esa terminal no estaba en la lista. No detuve ninguna terminal."));
        };
        let chosen = chosen.clone();
        // Consume the scope before I/O. The only subsequent approval is the normal single-target stop card.
        let reset = self.launch_reset.load(Ordering::SeqCst);
        *slot = None;
        drop(slot);
        let cancelled = || self.stop.load(Ordering::SeqCst) || self.launch_reset.load(Ordering::SeqCst) != reset;
        if !self.stop_scope_snapshot().is_ok_and(|fresh| fresh.0.contains(&chosen)) || cancelled() {
            return Some(finish(CHANGED));
        }
        if self.plan_mode() { return Some(finish(PLAN_REFUSAL)); }
        let proposal = self.stop_scoped_agent(chosen.target.reference);
        if cancelled() {
            self.drop_pending();
            return Some(finish("Cancelado. No hice nada."));
        }
        Some(match proposal {
            ToolOutcome::Ask(question) => finish(&question),
            ToolOutcome::Result(reply) => finish(reply.strip_prefix("refused: ").unwrap_or(&reply)),
        })
    }
}
