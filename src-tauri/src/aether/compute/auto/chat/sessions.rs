//! Conversations that are not in this PC: the ones that agents left in a machine of the person, and the steps of a job
//! of Aether (`cloud-<run>`). It only reads: it starts no machine and sends nothing but the question.
use super::*;
use crate::{
    aether::{compute::vm::gcloud::{self, sessions::{self as far, Ask, Program}}, refusal::Because},
    assistant::starts_with_inference_marker,
    model::{AgentEvent, Kind},
    native_transcript::SessionFilter,
};
use serde_json::json;

/// How the radar calls a job in a machine.
const CLOUD: &str = "cloud-";
/// Entries of one page. A question looks for its words in many more.
const PAGE: u64 = 40;
/// What goes around the rows of an answer.
const ROOM: usize = 500;
const ENTRY_CHARS: usize = 1_500;

/// Whether the call is about something outside this PC.
pub(in crate::aether) fn is_far(call: &Call) -> bool {
    !call.text("machine").is_empty() || call.tool == "session_read" && call.text("sessionId").starts_with(CLOUD)
}

/// How much of one entry is told: one alone never takes the whole answer.
fn entry_chars(budget: usize) -> usize { ENTRY_CHARS.min(budget / 4) }

/// The rows that fit in `room`, from the start or, if they are the last ones, from the end.
fn fitting(mut rows: Vec<Value>, room: usize, last: bool) -> (Vec<Value>, bool) {
    let whole = rows.len();
    if last { rows.reverse(); }
    let mut used = 0;
    rows.retain(|row| { used += row.to_string().len() + 1; used <= room });
    // One that does not fit ends the page: nothing may be missing in the middle of it.
    let cut = rows.len() < whole;
    if last { rows.reverse(); }
    (rows, cut)
}

fn program(source: &str) -> Result<Program, String> {
    Ok(match source {
        "" => Program::Any, "claude" => Program::Claude, "codex" => Program::Codex, "agy" => Program::Agy, "pi" | "gentle-shell" => Program::Pi,
        "opencode" => return Err(Because::NoTool.says("las sesiones de OpenCode en una máquina no se pueden leer desde aquí: no están en archivos de texto.")),
        other => return Err(Because::Arguments.says(&format!("«{}» no es una fuente: usa claude, codex, agy o pi.", clean(other, 40)))),
    })
}

fn has_words(text: &str, words: &[String]) -> bool {
    let text = crate::aether::investigation_intent::fold(text);
    words.iter().all(|word| text.contains(word.as_str()))
}

impl Aether {
    /// The registry as it is, without creating it or changing it.
    pub(super) fn cloud_registry(&self) -> Option<Store> {
        let dir = self.assistant.memory().and_then(|memory| memory.live_data_dir())?.join("compute");
        let path = dir.join("runs.db");
        if !std::fs::symlink_metadata(&path).is_ok_and(|at| at.file_type().is_file()) { return None; }
        let conn = rusqlite::Connection::open_with_flags(
            &path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ).ok()?;
        Some(Store { conn, dir, read_only: true })
    }

    /// The machines of the person, as `machine` takes them. What is read in this PC says nothing of them.
    pub(in crate::aether) fn other_machines(&self) -> Vec<String> {
        let Some(db) = self.cloud_registry() else { return Vec::new() };
        let known: Vec<Machine> = machines::list(&db.conn).unwrap_or_default().into_iter().filter(|m| m.state == "active").collect();
        vitals::named(&db, &known).into_iter().map(|(name, _)| clean(&name, 60)).take(6).collect()
    }

    pub(in crate::aether) fn far_session_tool(&self, call: &Call, budget: usize) -> ToolOutcome {
        self.state("investigando");
        let found = if call.tool == "session_read" && call.text("sessionId").starts_with(CLOUD) { self.cloud_session(call, budget) } else { self.machine_sessions(call, budget) };
        match found {
            Ok(page) => {
                self.emit(AetherEvent::Tool { tool: call.tool.clone(), ok: true, summary: "sesiones consultadas".into() });
                ToolOutcome::Result(page.to_string())
            }
            // What was refused before asking anybody says why in its first word.
            Err(why) if why.starts_with('[') => self.refuse(&call.tool, &why),
            Err(why) => {
                self.emit(AetherEvent::Tool { tool: call.tool.clone(), ok: false, summary: clean(&why, 160) });
                ToolOutcome::Result(format!("failed: {why}"))
            }
        }
    }

    fn machine_sessions(&self, call: &Call, budget: usize) -> Result<Value, String> {
        if self.read_only_host() { return Err(Because::Access.says("este servicio de solo lectura no sale de este PC.")); }
        let program = program(call.text("source").as_str())?;
        let filter = SessionFilter::from_args(&call.args).map_err(|why| Because::Arguments.says(&why))?;
        let id = call.text("sessionId");
        let id = id.rsplit(':').next().unwrap_or_default();
        if call.tool == "session_read" && !far::id_ok(id) { return Err(Because::Arguments.says("copia en sessionId el id entero que da session_list con esa misma machine.")); }

        let none = || Because::State.says("no hay ninguna máquina conectada a Aether. Se conecta con /equipos.");
        let db = self.cloud_registry().ok_or_else(none)?;
        let known: Vec<Machine> = machines::list(&db.conn)?.into_iter().filter(|m| m.state == "active").collect();
        let all = vitals::named(&db, &known);
        if all.is_empty() { return Err(none()); }
        let wanted = call.text("machine");
        let (name, accounts) = all.iter().find(|(name, accounts)| name.eq_ignore_ascii_case(&wanted) || accounts.iter().any(|m| m.id.eq_ignore_ascii_case(&wanted)))
            .ok_or_else(|| Because::Arguments.says(&format!("no hay ninguna máquina «{}». Las conectadas son: {}. Para este PC no pongas machine.",
                clean(&wanted, 60), all.iter().map(|(name, _)| clean(name, 60)).collect::<Vec<_>>().join(", "))))?;
        let name = clean(name, 60);
        let vm = vitals::google_now(&db, accounts)
            .ok_or_else(|| Because::NoTool.says(&format!("solo sé leer las sesiones de una máquina de Google Cloud, y «{name}» no lo es. Las de los trabajos de Aether sí, con su id cloud-….")))?
            .map_err(|why| Because::Access.says(&format!("no pude preguntar a Google por «{name}»: {why}.")))?
            .ok_or_else(|| Because::Access.says(&format!("Google no muestra ahora la máquina «{name}» en tu cuenta.")))?;
        if !vm.is_on() { return Err(Because::State.says(&format!("«{name}» está {}. No la enciendo para mirar: pregunta al usuario si quiere encenderla.", vm.says()))); }
        // The first connection of gcloud creates a key: that belongs to preparing the VM, which asks before.
        if !(cfg!(test) || gcloud::gcloud_ssh_key_exists()) {
            return Err(Because::Access.says(&format!("este PC todavía no se ha conectado a «{name}» con gcloud. «Prepara la VM» crea la clave, después de preguntarte.")));
        }
        let users: Vec<&str> = accounts.iter().map(|m| m.user.as_str()).take(far::ACCOUNTS).collect();
        // The first place is the account of the person, which may carry their address: it is not named.
        let whose = |place: u64| match place { 1 => "la tuya".to_owned(), n => (n as usize).checked_sub(2).and_then(|at| accounts.get(at)).map_or_else(|| "otra".into(), |m| m.id.clone()) };
        let runner = gcloud::runner_for(&db.dir);
        let unread = |why: String| format!("no pude leer las sesiones de «{name}»: {}", clean(&why, 260));

        if call.tool == "session_list" {
            let said = far::ask(runner.as_ref(), &vm, &users, Ask::List(program)).map_err(unread)?;
            let closed: Vec<String> = said.iter().filter(|v| v["closed"] == 1).filter_map(|v| v["who"].as_u64()).map(whose).collect();
            let mut rows: Vec<(u64, Value)> = Vec::new();
            for account in &said {
                for row in account["rows"].as_array().into_iter().flatten() {
                    let (Some(id), Some(at)) = (row["id"].as_str().filter(|id| far::id_ok(id)), row["time"].as_u64()) else { continue };
                    let (title, folder) = (clean(row["title"].as_str().unwrap_or_default(), 120), clean(row["cwd"].as_str().unwrap_or_default(), 160));
                    if starts_with_inference_marker(row["title"].as_str().unwrap_or_default()) || !filter.matches(id, Some(&title), Some(&folder), None, Some(at)) { continue; }
                    rows.push((at, json!({"id": id, "source": clean(row["source"].as_str().unwrap_or_default(), 12), "title": title, "folder": folder,
                        "updated": db.day(at), "account": whose(account["who"].as_u64().unwrap_or(0))})));
                }
            }
            rows.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
            let (matched, limit) = (rows.len(), call.args["limit"].as_u64().unwrap_or(20).clamp(1, 50) as usize);
            let (rows, _) = fitting(rows.into_iter().take(limit).map(|(_, row)| row).collect(), budget.saturating_sub(ROOM), false);
            let mut page = json!({"machine": name, "shown": rows.len(), "found": matched, "sessions": rows,
                "note": "solo de esta máquina, sin las de OpenCode; lee una con session_read y la misma machine"});
            if !closed.is_empty() { page["notRead"] = json!(format!("no pude mirar estas cuentas: {}", closed.join(", "))); }
            return Ok(page);
        }

        let words: Vec<String> = call.text("query").split_whitespace().take(8).map(crate::aether::investigation_intent::fold).collect();
        let from = call.args["at"].as_u64().filter(|at| *at > 0);
        let count = if words.is_empty() { PAGE } else { far::ENTRIES };
        let said = far::ask(runner.as_ref(), &vm, &users, Ask::Read { program, id, from, count }).map_err(unread)?;
        if said.iter().any(|v| v["large"] == 1) { return Err(Because::Limit.says("esa conversación pesa más de 256 MB y no la leo entera.")); }
        let Some(found) = said.iter().find(|v| v["entries"].is_array()) else {
            return Err(Because::State.says(&format!("«{name}» no tiene esa sesión en las cuentas que puedo leer. Búscala con session_list y machine.")));
        };
        let rows: Vec<Value> = found["entries"].as_array().into_iter().flatten().filter_map(|row| {
            let (n, text) = (row["n"].as_u64()?, clean(row["text"].as_str()?, entry_chars(budget)));
            (words.is_empty() || has_words(&text, &words)).then(|| json!({"n": n, "at": clean(row["at"].as_str().unwrap_or_default(), 40),
                "who": if row["who"] == "user" { "user" } else { "assistant" }, "text": text}))
        }).collect();
        let (rows, _) = fitting(rows, budget.saturating_sub(ROOM), from.is_none());
        let total = found["total"].as_u64().unwrap_or(0);
        let mut page = json!({"machine": name, "source": clean(found["source"].as_str().unwrap_or_default(), 12), "sessionId": id,
            "updated": found["time"].as_u64().map(|at| db.day(at)), "total": total, "entries": rows});
        if words.is_empty() {
            if let Some(last) = edge(&page, true).filter(|last| *last < total) { page["next"] = json!({"at": last + 1}); }
            if let Some(first) = edge(&page, false).filter(|first| *first > 1) { page["before"] = json!({"at": first.saturating_sub(PAGE).max(1)}); }
        } else {
            let start = from.unwrap_or_else(|| (total + 1).saturating_sub(count).max(1));
            page["searched"] = json!({"from": start, "to": (start + count - 1).min(total)});
        }
        Ok(page)
    }

    /// What the radar saw of a job of Aether while it followed it or, if it saw nothing, the steps that the machine keeps.
    fn cloud_session(&self, call: &Call, budget: usize) -> Result<Value, String> {
        let id = call.text("sessionId");
        let run = id.trim_start_matches(CLOUD).to_lowercase();
        if !(8..=32).contains(&run.len()) || !run.bytes().all(|b| b.is_ascii_hexdigit()) { return Err(Because::Arguments.says("copia el id cloud-… entero, como sale en el mundo.")); }
        let all = self.assistant.events_arc();
        let wanted = format!("{CLOUD}{run}");
        let mut steps: Vec<AgentEvent> = all.iter().filter(|event| event.session_id.starts_with(&wanted)).cloned().collect();
        let mut from = "lo que Aether vio mientras lo seguía";
        if !steps.iter().any(told) {
            if self.read_only_host() { return Err(Because::Access.says("Aether no vio los pasos de ese trabajo, y este servicio de solo lectura no sale de este PC.")); }
            let none = || Because::State.says("no hay ningún trabajo de Aether con ese id. Mira el estado de la nube.");
            if self.cloud_registry().is_none() { return Err(none()); }
            let db = self.cloud_store()?;
            let job = jobs(&db, None)?.into_iter().find(|job| job.id().starts_with(&run)).ok_or_else(none)?;
            if job.agent().is_none() { return Err(Because::NoTool.says("ese trabajo es una compilación, no un agente: pide su resultado con cloud_machine y action result.")); }
            let origin = Origin::of(&db, job.id()).ok_or_else(|| Because::Access.says("ese trabajo no se lanzó desde el chat. Consulta su resultado con /llevar."))?;
            self.compute_folder(&origin.root.to_string_lossy()).map_err(|why| Because::Access.says(&format!("el proyecto de ese trabajo no está a mi alcance: {why}.")))?;
            steps = super::super::live::steps(&db, &job, &origin.root, &now_ms, &*self.cloud_link());
            from = "los pasos que guarda la máquina; no tienen hora";
            if !steps.iter().any(told) {
                return Err(format!("la máquina no dio los pasos de ese trabajo: puede estar apagada, haberlos borrado o no saber darlos. Su resultado está en cloud_machine con action result e id {:.8}.", job.id()));
            }
        }
        let timed = from.starts_with("lo que");
        let words: Vec<String> = call.text("query").split_whitespace().take(8).map(crate::aether::investigation_intent::fold).collect();
        let rows: Vec<Value> = steps.iter().filter(|event| told(event)).enumerate().filter_map(|(at, event)| {
            let text = clean(event.text.as_deref().or(event.detail.as_deref())?, entry_chars(budget));
            let mut row = json!({"n": at + 1, "what": match event.kind { Kind::Message => "dice", Kind::ToolStart => "hace", Kind::Error => "fallo", _ => "salida" }, "text": text});
            if timed { row["at"] = json!(event.ts); }
            (words.is_empty() || has_words(&text, &words)).then_some(row)
        }).collect();
        let total = steps.iter().filter(|event| told(event)).count() as u64;
        let at = call.args["at"].as_u64().filter(|at| *at > 0);
        let rows: Vec<Value> = match at { Some(at) => rows.into_iter().filter(|row| row["n"].as_u64() >= Some(at)).collect(), None => rows };
        let (rows, cut) = fitting(rows, budget.saturating_sub(ROOM), at.is_none());
        let mut page = json!({"sessionId": steps.first().map(|event| event.session_id.clone()), "from": from, "total": total, "entries": rows});
        if let Some(n) = edge(&page, at.is_some()).filter(|_| cut) {
            if at.is_some() { page["next"] = json!({"at": n + 1}); } else { page["before"] = json!({"at": n.saturating_sub(PAGE).max(1)}); }
        }
        Ok(page)
    }
}

/// The number of the last entry of a page, or of the first.
fn edge(page: &Value, last: bool) -> Option<u64> {
    let rows = page["entries"].as_array()?;
    (if last { rows.last() } else { rows.first() })?["n"].as_u64()
}

/// Its thoughts stay out, as in every other session.
fn told(event: &AgentEvent) -> bool {
    matches!(event.kind, Kind::Message | Kind::ToolStart | Kind::Error | Kind::Observation) && (event.text.is_some() || event.detail.is_some())
}
