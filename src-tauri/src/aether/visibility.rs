//! Hiding and deleting agents from the chat: `hide_agent`, `unhide_agent`, `hidden_agents` (read-only) and
//! `delete_agent`. See docs/aether-agent-visibility.md.
//!
//! An agent is named the way the user sees it: a session id (the event store or the terminal host knows it), a
//! hosted terminal (`t-...` or its id) or a mission's id or slug. Nothing is guessed: an unknown name is refused.
//! Hide is a reversible view flag and runs at once (audited). Delete forgets what Radar stored, so it asks first
//! (`ask_op`); an agent a terminal of the host runs (internal) is also stopped. A process or a file that Radar did
//! not start or create is never touched: no transcript, no configuration, no kill of an external agent.
use crate::aether::protocol::Call;
use crate::aether::{Aether, AetherEvent, Op, ToolOutcome};
use crate::assistant::clean;
use crate::terminal::protocol::PROGRAM_GENTLE_SHELL as GENTLE_SHELL;
use crate::persistence::hidden::terminal_keys;
use crate::persistence::AuditEntry;
use crate::terminal::protocol::SessionInfo;

/// Agents listed in one `hidden_agents` answer (the newest flags first).
const MAX_ROWS: usize = 30;

/// One agent the user hid or deleted, said the way the user knows it. A deleted one keeps only its id: what Aether stored
/// of it was forgotten.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HiddenRow {
    /// The flagged id, which `unhide_agent` takes.
    pub session: String,
    /// The terminal of the host that runs it, without the `t-`.
    pub terminal: Option<String>,
    /// Its program (`codex`, `gentle-shell`…); empty when nothing says it.
    pub agent: String,
    pub project: Option<String>,
    /// The title of its terminal.
    pub title: String,
    pub hidden_at: u64,
    pub deleted: bool,
    /// Its terminal still runs.
    pub alive: bool,
}

/// An agent resolved against what the store and the terminal host hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Agent {
    /// The session id the hidden flag and the stored rows are keyed by; none while a terminal has not been linked to one.
    pub session: Option<String>,
    /// The terminal of the host that runs it (internal agents only), without the `t-`.
    pub hosted: Option<String>,
    /// How the question names it.
    pub label: String,
}

impl Aether {
    /// `hide_agent`: removes the agent from every view until `unhide_agent`. Nothing is erased. No confirmation.
    pub(in crate::aether) fn hide_agent(&self, call: &Call) -> ToolOutcome {
        const TOOL: &str = "hide_agent";
        let (agent, session, memory) = match self.visible_target(TOOL, call) { Ok(t) => t, Err(refused) => return refused };
        if super::batch::collecting() {
            let what = format!("Ocultar {} ({session}) sin borrar sus datos", agent.label);
            return super::batch::visibility(true, vec![session], what);
        }
        if memory.is_agent_hidden(&session) { return self.said(TOOL, "Ese agente ya estaba oculto; unhide_agent lo vuelve a mostrar"); }
        if let Err(why) = self.audited(&memory, "aether_hide_agent", &session, || memory.hide_agent(&session, crate::collector::now_ms())) {
            return self.refuse(TOOL, &why);
        }
        self.said(TOOL, &format!("Oculté {}: ya no aparece en la terminal ni en lo que yo listo; no borré nada y puedes mostrarlo de nuevo cuando quieras", agent.label))
    }

    /// `unhide_agent`: shows a hidden agent again (what a delete removed is not recovered).
    pub(in crate::aether) fn unhide_agent(&self, call: &Call) -> ToolOutcome {
        const TOOL: &str = "unhide_agent";
        let Some(memory) = self.assistant.memory() else { return self.refuse(TOOL, NO_STORE) };
        let raw = Self::wanted(call);
        let list = self.assistant.terminals().and_then(|t| t.list().ok()).unwrap_or_default();
        let sessions = match self.flagged_sessions(&raw, &memory, &list) { Ok(s) => s, Err(why) => return self.refuse(TOOL, &why) };
        if super::batch::collecting() {
            let what = format!("Volver a mostrar {} sin recuperar datos eliminados", sessions.join(", "));
            return super::batch::visibility(false, sessions, what);
        }
        let was_deleted = memory.hidden_agents().iter().any(|h| h.deleted && sessions.contains(&h.session_id));
        let mut shown = false;
        for session in &sessions {
            match self.audited(&memory, "aether_unhide_agent", session, || memory.unhide_agent(session)) { Ok(s) => shown |= s, Err(why) => return self.refuse(TOOL, &why) };
        }
        let session = &sessions[0];
        if !shown { return self.refuse(TOOL, &format!("«{}» no está oculto; consulta hidden_agents", clean(session, 60))); }
        let agent = self.resolve_any(session, &list).ok();
        let recent = || {
            let last = self.assistant.identities(&[session.as_str()].into()).get(session).map(|seen| seen.last_ts);
            last.is_some_and(|ts| crate::collector::now_ms().saturating_sub(ts) <= crate::assistant::LIVE_WINDOW_MS)
        };
        let note = if was_deleted {
            "; estaba borrado: lo que Radar guardó de él no se recupera, solo vuelve a verse lo que observe desde ahora"
        } else if agent.as_ref().is_none_or(|a| a.hosted.is_none()) && !recent() {
            "; no tiene actividad reciente: aparecerá en el radar cuando vuelva a trabajar"
        } else { "" };
        let label = agent.map_or_else(|| format!("«{}»", clean(session, 60)), |a| a.label);
        self.said(TOOL, &format!("Volví a mostrar a {label}{note}"))
    }

    /// `/open` of a terminal the user had hidden: shows it again (every flag that hid it, audited as `unhide_agent`) and
    /// returns it. `None`, and nothing changes, for one that was not hidden or that the user deleted.
    pub(crate) fn show_terminal(&self, id: &str) -> Result<Option<SessionInfo>, String> {
        let Some(memory) = self.assistant.memory() else { return Ok(None) };
        let list = self.assistant.terminals().and_then(|t| t.list().ok()).unwrap_or_default();
        let Some(terminal) = list.into_iter().find(|s| s.id == id && !self.assistant.internal_terminal(s)) else { return Ok(None) };
        let keys = terminal_keys(&terminal);
        let flags: Vec<_> = memory.hidden_agents().into_iter().filter(|h| keys.contains(&h.session_id)).collect();
        if flags.is_empty() || flags.iter().any(|h| h.deleted) { return Ok(None); }
        for flag in &flags {
            self.audited(&memory, "aether_unhide_agent", &flag.session_id, || memory.unhide_agent(&flag.session_id))?;
        }
        Ok(Some(terminal))
    }

    /// What the user hid or deleted, each named by what is known of it: the terminal of `list` (the host's) that runs it,
    /// else its newest event, else its record. One row per agent, first the ones that can be seen at once: the ones that
    /// run, then the last hidden; what nothing names and what was deleted go last.
    pub(crate) fn hidden_rows(&self, list: &[SessionInfo]) -> Vec<HiddenRow> {
        let Some(memory) = self.assistant.memory() else { return Vec::new() };
        let flags = memory.hidden_agents();
        let hosts: Vec<(Vec<String>, &SessionInfo)> = list.iter().filter(|s| !self.assistant.internal_terminal(s)).map(|s| (terminal_keys(s), s)).collect();
        let seen = self.assistant.identities(&flags.iter().filter(|h| !h.deleted).map(|h| h.session_id.as_str()).collect());
        let mut rows: Vec<HiddenRow> = Vec::new();
        for flag in flags {
            let host = hosts.iter().find(|(keys, _)| keys.contains(&flag.session_id)).map(|(_, s)| *s);
            if let Some(row) = host.and_then(|s| rows.iter_mut().find(|r| r.terminal.as_ref() == Some(&s.id))) {
                row.hidden_at = row.hidden_at.max(flag.hidden_at);
                row.deleted |= flag.deleted;
                continue;
            }
            let mut row = HiddenRow { hidden_at: flag.hidden_at, deleted: flag.deleted, ..HiddenRow::default() };
            if let Some(s) = host {
                let run = s.agents.iter().rev().find(|a| a.running()).map(|a| (&a.agent, &a.cwd));
                let (agent, folder) = run.unwrap_or((&s.program, &s.cwd));
                (row.terminal, row.agent, row.project) = (Some(s.id.clone()), agent.clone(), Some(folder.clone()));
                (row.title, row.alive) = (s.title.clone(), s.alive);
            } else if !flag.deleted {
                let known = seen.get(&flag.session_id).map(|e| (agent_word(e.agent), e.source.clone().unwrap_or_default(), e.project.clone()))
                    .or_else(|| memory.recorded_agent(&flag.session_id));
                if let Some((agent, source, project)) = known {
                    row.agent = if source == GENTLE_SHELL { source } else { agent };
                    row.project = project;
                }
            }
            row.session = flag.session_id;
            rows.push(row);
        }
        rows.sort_by_key(|r| (r.deleted, !r.alive, r.agent.is_empty(), std::cmp::Reverse(r.hidden_at)));
        rows
    }

    /// `hidden_agents`: what the user hid or deleted and when. Read-only.
    pub(in crate::aether) fn hidden_agents(&self, budget: usize) -> ToolOutcome {
        const TOOL: &str = "hidden_agents";
        self.state("investigando");
        if self.assistant.memory().is_none() { return self.refuse(TOOL, NO_STORE); }
        let list = self.assistant.terminals().and_then(|t| t.list().ok()).unwrap_or_default();
        let mut rows = self.hidden_rows(&list);
        let total = rows.len();
        rows.truncate(MAX_ROWS);
        let to_json = |rows: &[HiddenRow]| rows.iter().map(|h| {
            let mut row = serde_json::json!({ "sessionId": clean(&h.session, 120), "hiddenAt": h.hidden_at, "deleted": h.deleted });
            if !h.agent.is_empty() { row["agent"] = clean(&h.agent, 40).into(); }
            if let Some(project) = &h.project { row["project"] = clean(project, 120).into(); }
            if let Some(terminal) = &h.terminal {
                row["terminal"] = format!("t-{terminal}").into();
                row["alive"] = h.alive.into();
            }
            row
        }).collect::<Vec<_>>();
        let note = "agentes que el usuario ocultó (reversible con unhide_agent) o borró (lo que Radar guardó de ellos ya no existe); sin ellos en las demás listas";
        let mut shown = rows.len();
        let answer = loop {
            let answer = serde_json::json!({ "state": "hidden_agents", "rows": to_json(&rows[..shown]), "total": total, "truncated": shown < total, "note": note }).to_string();
            if answer.chars().count() <= budget || shown <= 1 { break answer; }
            shown -= 1;
        };
        self.emit(AetherEvent::Tool { tool: TOOL.into(), ok: true, summary: format!("{total} agentes ocultos o borrados") });
        ToolOutcome::Result(answer)
    }

    /// `delete_agent`: asks first (the question names what is forgotten and what is not touched).
    pub(in crate::aether) fn delete_agent(&self, call: &Call) -> ToolOutcome {
        const TOOL: &str = "delete_agent";
        let Some(_) = self.assistant.memory() else { return self.refuse(TOOL, NO_STORE) };
        let raw = Self::wanted(call);
        let list = self.assistant.terminals().and_then(|t| t.list().ok()).unwrap_or_default();
        let agent = match self.resolve_any(&raw, &list) { Ok(a) => a, Err(why) => return self.refuse(TOOL, &why) };
        // Stopping a running terminal weighs what `stop_agent` does: a plain yes, not the danger phrase.
        self.ask_op(Op::DeleteAgent(Box::new(agent)), Vec::new())
    }

    /// After the user's yes (inside `run_op`, so the audit row already exists): stop an internal agent, then forget
    /// what Radar stored. The `Terminals` seam has no `forget`: a stopped terminal stays listed as exited until the
    /// user closes it from the terminals tab.
    pub(in crate::aether) fn run_delete_agent(&self, agent: &Agent) -> Result<String, String> {
        let memory = self.assistant.memory().ok_or(NO_STORE)?;
        let mut said = Vec::new();
        if let Some(hosted) = &agent.hosted {
            let term = self.assistant.terminals().ok_or("no hay conexión con las terminales de Radar; no borré nada")?;
            let list = term.list().map_err(|e| format!("no pude consultar las terminales: {}; no borré nada", clean(&e.message, 120)))?;
            // Only a terminal the host still holds is stopped, and only while it runs.
            match list.iter().find(|s| &s.id == hosted) {
                Some(s) if s.alive => {
                    term.kill(hosted).map_err(|e| format!("no pude detener la terminal t-{hosted}: {}; no borré nada", clean(&e.message, 120)))?;
                    said.push(format!("detuve la terminal t-{hosted}"));
                }
                Some(_) => said.push(format!("la terminal t-{hosted} ya había terminado")),
                None => said.push(format!("la terminal t-{hosted} ya no estaba en el host")),
            }
        }
        match &agent.session {
            Some(session) => {
                let report = memory.delete_agent(session, crate::collector::now_ms())?;
                said.push(format!("olvidé lo que Radar guardó de {} ({} registros, {} resúmenes de herramientas, {} recibos de verificación) y lo oculté", agent.label, report.records, report.digests, report.receipts));
            }
            None => said.push("no tenía sesión observada: no había nada guardado que olvidar".to_owned()),
        }
        if agent.hosted.is_some() { said.push("la terminal sigue listada como terminada hasta que la cierres en la pestaña de terminales".to_owned()); }
        said.push("no toqué transcripciones ni configuración de ninguna herramienta".to_owned());
        let text = said.join("; ");
        self.emit(AetherEvent::Tool { tool: "delete_agent".into(), ok: true, summary: clean(&text, 200) });
        Ok(format!("{}.", capitalize(&text)))
    }

    /// The agent argument (`session`, else `target`, else `mission`).
    fn wanted(call: &Call) -> String {
        ["session", "target", "mission"].into_iter().map(|k| call.text(k)).find(|t| !t.is_empty()).unwrap_or_default()
    }

    /// The session to hide and the memory that holds the flag, for an agent that is listed now.
    fn visible_target(&self, tool: &str, call: &Call) -> Result<(Agent, String, std::sync::Arc<crate::persistence::Memory>), ToolOutcome> {
        let Some(memory) = self.assistant.memory() else { return Err(self.refuse(tool, NO_STORE)) };
        let list = self.assistant.terminals().and_then(|t| t.list().ok()).unwrap_or_default();
        let agent = self.resolve_any(&Self::wanted(call), &list).map_err(|why| self.refuse(tool, &why))?;
        let Some(session) = agent.session.clone() else {
            return Err(self.refuse(tool, &format!("{} todavía no tiene una sesión observada que ocultar; espera a que escriba algo o detenlo con stop_agent", agent.label)));
        };
        Ok((agent, session, memory))
    }

    /// The flagged ids of something already hidden (what `unhide_agent` accepts): a flagged id, or a mission/terminal
    /// that links to one. A terminal of the host brings every flag that hides it, or it would stay hidden; the one that
    /// was named goes first. Never empty.
    fn flagged_sessions(&self, raw: &str, memory: &crate::persistence::Memory, list: &[SessionInfo]) -> Result<Vec<String>, String> {
        let raw = raw.trim();
        if raw.is_empty() { return Err("falta decir a qué agente: su id de sesión (consulta hidden_agents)".into()); }
        let flagged: Vec<String> = memory.hidden_agents().into_iter().map(|h| h.session_id).collect();
        let hosted = self.resolve_any(raw, list).ok().and_then(|agent| agent.hosted);
        let terminal = list.iter().map(|s| (s, terminal_keys(s))).find(|(s, keys)| Some(&s.id) == hosted.as_ref() || keys.iter().any(|k| k == raw));
        let mut found: Vec<String> = terminal.map(|(_, keys)| keys.into_iter().filter(|k| flagged.contains(k)).collect()).unwrap_or_default();
        if flagged.iter().any(|id| id == raw) {
            found.retain(|id| id != raw);
            found.insert(0, raw.to_owned());
        }
        if !found.is_empty() { return Ok(found); }
        Err(format!("«{}» no está entre los agentes ocultos; consulta hidden_agents", clean(raw, 60)))
    }

    /// Resolves a name against the sessions the store lists, the ones already hidden, the terminal host and the missions.
    pub(in crate::aether) fn resolve_any(&self, raw: &str, list: &[SessionInfo]) -> Result<Agent, String> {
        let raw = raw.trim();
        if raw.is_empty() {
            return Err("falta decir a qué agente: su id de sesión (agent_tree), su terminal t-... o el id o nombre corto de su misión".into());
        }
        let events = self.assistant.events();
        let label_of = |session: &str| -> String {
            match events.iter().rev().find(|e| e.session_id == session) {
                Some(e) => format!("«{} · {}»", serde_json::to_value(e.agent).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default(), clean(e.project.as_deref().unwrap_or("proyecto sin nombre"), 60)),
                None => format!("«sesión {}»", clean(session, 60)),
            }
        };
        let terminal = |s: &SessionInfo| -> Agent {
            let label = match &s.linked_session_id {
                Some(l) => format!("{} (terminal t-{})", label_of(l), s.id),
                None => format!("«terminal t-{} · {} · {}»", s.id, clean(&s.program, 30), clean(&s.cwd, 80)),
            };
            Agent { session: s.linked_session_id.clone(), hosted: Some(s.id.clone()), label }
        };
        // A terminal of the host, by its ref or its id.
        let id = raw.strip_prefix("t-").unwrap_or(raw);
        if let Some(s) = list.iter().find(|s| s.id == id) { return Ok(terminal(s)); }
        if raw.starts_with("t-") { return Err(format!("no encuentro la terminal «{}» en el host; consulta terminal_agents", clean(raw, 40))); }
        // A mission, by its id or slug.
        let mission = self.missions.lock().unwrap().iter().rev().find(|m| m.request.id == raw || m.request.plan.slug == raw).cloned();
        if let Some(m) = mission {
            return match list.iter().find(|s| s.id == m.hosted) {
                Some(s) => Ok(terminal(s)),
                None => Err(format!("la terminal de la misión «{}» ya no está en el host; no hay agente que borrar ahí", clean(&m.request.plan.slug, 40))),
            };
        }
        // A session: one a terminal of the host runs is internal, any other is external.
        if let Some(s) = list.iter().find(|s| s.linked_session_id.as_deref() == Some(raw)) { return Ok(terminal(s)); }
        let known = events.iter().any(|e| e.session_id == raw) || self.assistant.memory().is_some_and(|m| m.hidden_agents().iter().any(|h| h.session_id == raw));
        if known { return Ok(Agent { session: Some(raw.to_owned()), hosted: None, label: label_of(raw) }); }
        Err(format!("no encuentro ningún agente «{}»; usa un id de sesión de agent_tree, una terminal t-... de terminal_agents o el id o nombre corto de una misión", clean(raw, 60)))
    }

    /// Runs `action` with its audit row written first and closed after; with no audit log nothing runs.
    fn audited<T>(&self, memory: &crate::persistence::Memory, kind: &str, target: &str, action: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        audited(memory, kind, target, action)
    }

    /// Apply the exact stored IDs on the card, not a fresh expansion of a terminal alias.
    pub(super) fn apply_visibility(&self, hide: bool, sessions: &[String]) -> Result<String, String> {
        let memory = self.assistant.memory().ok_or(NO_STORE)?;
        let mut results = Vec::new();
        for session in sessions {
            if hide {
                if !memory.is_agent_hidden(session) {
                    self.audited(&memory, "aether_hide_agent", session, || memory.hide_agent(session, crate::collector::now_ms()))?;
                }
                results.push(format!("Oculto: {session}"));
            } else {
                let shown = self.audited(&memory, "aether_unhide_agent", session, || memory.unhide_agent(session))?;
                results.push(if shown { format!("Visible: {session}") } else { format!("Ya no estaba oculto: {session}") });
            }
        }
        Ok(results.join("; "))
    }

    /// A plain result line for the model, with the tool event the chat shows.
    fn said(&self, tool: &str, text: &str) -> ToolOutcome {
        self.emit(AetherEvent::Tool { tool: tool.into(), ok: true, summary: clean(text, 160) });
        ToolOutcome::Result(text.to_owned())
    }
}

/// The word of an agent, as the listings write it.
fn agent_word(agent: crate::model::Agent) -> String {
    serde_json::to_value(agent).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

const NO_STORE: &str = "no hay base de datos de Aether abierta; no se puede ocultar ni borrar nada ahora";

/// Runs `action` with its audit row written first and closed after; with no audit log nothing runs.
fn audited<T>(memory: &crate::persistence::Memory, kind: &str, target: &str, action: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let id = uuid::Uuid::new_v4().to_string();
    memory.audit_insert(&AuditEntry {
        id: id.clone(), timestamp: crate::collector::now_ms(), action_kind: kind.into(), target_session: Some(clean(target, 300)),
        payload: String::new(), approved_by_user: false, execution_status: "pending".into(),
    }).map_err(|_| "no se pudo escribir el registro de auditoría; no se ejecutó nada".to_owned())?;
    let result = action();
    let _ = memory.audit_update_status(&id, if result.is_ok() { "auto_ok" } else { "failed" });
    result
}

/// What `hide_all` did with the ids it was given.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct HideAll {
    /// Flagged hidden now.
    pub hidden: usize,
    /// Already hidden before: left as they were.
    pub already: usize,
    /// Could not be flagged (an invalid id, or no audit row could be written), with the first reason.
    pub failed: usize,
    pub why: Option<String>,
}

/// Clearing the radar (`/clear`, `D` in the TUI): flags every id hidden, the same reversible view flag `hide_agent`
/// writes, with the same audit row each. The ids are what the radar lists (`tui::radar::host_row_id`: a session id, or
/// `t-<id>` for a hosted terminal not yet linked to one), which every listing already filters. Nothing is erased, no
/// process is touched, nothing is asked; `unhide_agent` takes each one back. Blank and repeated ids are skipped.
pub(crate) fn hide_all(memory: &crate::persistence::Memory, ids: &[String], now: u64) -> HideAll {
    let mut done = HideAll::default();
    let mut seen = std::collections::HashSet::new();
    for id in ids.iter().map(|id| id.trim()).filter(|id| !id.is_empty()) {
        if !seen.insert(id) { continue; }
        if memory.is_agent_hidden(id) { done.already += 1; continue; }
        match audited(memory, "aether_hide_agent", id, || memory.hide_agent(id, now)) {
            Ok(()) => done.hidden += 1,
            Err(why) => {
                done.failed += 1;
                done.why.get_or_insert(why);
            }
        }
    }
    done
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// What the confirmation says it will do.
pub(crate) fn summary(agent: &Agent) -> String {
    let stop = if agent.hosted.is_some() { "detener su terminal (y todo lo que inició) y " } else { "" };
    let session = if agent.session.is_some() { "olvidar lo que Radar guardó de él (sus registros, resúmenes de herramientas y recibos de verificación; no se recupera) y ocultarlo" } else { "no hay nada guardado que olvidar" };
    format!(
        "borrar {}: {stop}{session}. NO borro archivos de otras herramientas (transcripciones, configuración) ni toco procesos que Radar no inició",
        agent.label,
    )
}
