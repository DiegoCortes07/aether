//! A visit never reopens the original receipt or authorizes an agent start.
//! An exited SSH process is a reason to ask, not evidence of remote success.
use super::*;
use crate::aether::compute::{attach, continuity::Query, loss, store::History, CloudTab};
use crate::terminal::protocol::{SessionInfo, PROGRAM_CLOUD};
use crate::assistant::actions::Terminals;

/// No outcome yet: the listener of the terminal (`after_view`) brings the work once the person leaves it.
pub(super) const OPEN: &str = "La terminal sigue abierta. Cuando salgas del agente traeré el resultado.";
const UNKNOWN: &str = "sin contacto: no se sabe si terminó la visita a la terminal";
const NO_HOST: &str = "no pude abrir la terminal. Si hay terminales de otra versión, ciérralas y vuelve a pedirla. El encargo sigue registrado";

fn open_host_error(err: &crate::terminal::protocol::TermError) -> String {
    match err.code.as_str() {
        "host_build_mismatch" | "host_outdated" | "host_stale" => format!(
            "no pude abrir la terminal: {} El encargo sigue registrado.",
            clean(&err.message, 260)
        ),
        "unavailable" | "no_host" | "disconnected" | "timeout" => format!(
            "no pude conectar con el host de terminales ({}). El encargo sigue registrado.",
            clean(&err.message, 200)
        ),
        "bad_cwd" => "no pude abrir la terminal: la carpeta del proyecto no es válida para el host local. El encargo sigue registrado.".into(),
        _ => format!("no pude abrir la terminal ({}). El encargo sigue registrado.", clean(&err.message, 200)),
    }
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum State { Running, Completed, Unavailable }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Visit { visit: u64, state: State }

impl Visit {
    pub(super) fn complete(&self) -> Option<u64> {
        (self.state == State::Completed && self.visit > 0).then_some(self.visit)
    }
}

pub(super) fn parse(value: Value) -> Result<Visit, String> {
    serde_json::from_value::<Visit>(value).ok().filter(|v| v.visit <= 10_000).ok_or_else(|| UNKNOWN.into())
}

fn query(db: &Store, r: &Record, now: &dyn Fn() -> u64, link: &Transport<'_>) -> Result<Visit, String> {
    parse(continuity::query(db, r, Query::Visit, now, link).map_err(|_| UNKNOWN)?)
}

fn enabled(db: &Store, r: &Record) -> bool {
    r.agent().is_some() && !r.stop_requested && !loss::closed_by_user(r)
        && Origin::of(db, r.id()).is_some_and(|o| o.terminal)
}

/// Only a chat approval covers automatic import. Never adopt a manual /llevar run.
pub(super) fn delivery(db: &Store, r: &Record, io: &Io<'_>) -> Result<Option<u64>, String> {
    if !enabled(db, r) || r.outcome != Some(Outcome::Passed) { return Ok(None); }
    let visit = query(db, r, io.now, io.request)?;
    match visit.state {
        State::Running => Err(OPEN.into()),
        State::Unavailable => Err("La visita no terminó correctamente; no se trae su contenido.".into()),
        State::Completed => Ok(visit.complete()),
    }
}

pub(super) fn pending(db: &Store, r: &Record, io: &Io<'_>) -> bool {
    delivery(db, r, io).ok().flatten().is_some_and(|n| n > deliver::visited(db, r))
}

pub(super) fn can_open(r: &Record) -> bool {
    r.agent().is_some() && !r.stop_requested && (r.phase == Phase::Active || continuity::result_target(r).is_ok())
}

fn approved_tab(db: &Store, root: &Path, r: &Record) -> Result<CloudTab, String> {
    let origin = Origin::of(db, r.id()).filter(|o| o.root == root)
        .ok_or("no encontré la autorización del chat para abrir esa terminal. Para encargos manuales usa /llevar actividad <id> actualizar")?;
    if !origin.terminal || !can_open(r) || loss::closed_by_user(r) {
        return Err("ese encargo no tiene terminal. Actualiza el nodo con el instalador antes del siguiente encargo".into());
    }
    let target = attach::terminal_target(r)?;
    let machine = target.current(&db.conn, &r.plan.run)?;
    if target.registry.is_none() || machine.state != "active" || now_ms() >= r.plan.run.permit.deadline_ms {
        return Err("la máquina no está activa o se agotó el plazo del encargo".into());
    }
    Ok(CloudTab { root: origin.root, agent: r.agent_name().into(), machine: machine.id, run: r.id().into() })
}

impl Aether {
    /// Local registry only. No SSH, model call or automatic delivery while browsing.
    pub(crate) fn cloud_tabs(&self) -> Result<Vec<CloudTab>, String> {
        if self.read_only_host() { return Err(READ_ONLY_REFUSAL.into()); }
        let db = self.cloud_store()?;
        db.writable()?;
        let mut tabs = Vec::new();
        for r in db.history(None, History::Agent)? {
            if !can_open(&r) || now_ms() >= r.plan.run.permit.deadline_ms { continue; }
            let Some(origin) = Origin::of(&db, r.id()) else { continue };
            let Some(path) = origin.root.to_str() else { continue };
            if !origin.terminal || !self.compute_folder(path).is_ok_and(|root| root == origin.root) { continue; }
            if let Ok(tab) = approved_tab(&db, &origin.root, &r) { tabs.push(tab); }
        }
        Ok(tabs)
    }

    pub(crate) fn open_cloud_tab(&self, tab: &CloudTab) -> Result<SessionInfo, String> {
        if self.read_only_host() { return Err(READ_ONLY_REFUSAL.into()); }
        if !attach::valid_run(&tab.run) { return Err(NO_HOST.into()); }
        let mut db = self.cloud_store()?;
        db.writable()?;
        let (root, project) = self.cloud_project_of(&mut db, tab.root.to_str())?;
        let r = db.lookup(&project, &tab.run)?;
        if approved_tab(&db, &root, &r)? != *tab { return Err(NO_HOST.into()); }
        let chat = self.origin();
        let view = self.open_view(&db, &root, &r, &chat)?;
        if r.phase != Phase::Ended { let _ = self.cloud_resume(&db, &r, &root, None, chat); }
        Ok(view)
    }

    pub(super) fn cloud_terminal(&self, req: &Request) -> Result<String, String> {
        if req.agent.is_some() || req.task.is_some() || req.level.is_some() || req.machine.is_some() {
            return Err("para abrir una terminal indica solo la carpeta y, si hace falta, el id del encargo".into());
        }
        let mut db = self.cloud_store()?;
        let (root, project) = self.cloud_project_of(&mut db, given(&req.folder))?;
        let r = pick(&db, &project, given(&req.id), can_open, "no hay un agente con una terminal disponible en este proyecto")?;
        let chat = self.origin();
        self.open_view(&db, &root, &r, &chat)?;
        if r.phase != Phase::Ended { let _ = self.cloud_resume(&db, &r, &root, None, chat); }
        Ok(format!("La terminal de {} @{} está en la lista del proyecto. Selecciona su fila y pulsa Intro.", r.agent_name(), r.plan.run.destination))
    }

    /// What the person does in the terminal comes back to `chat`, whatever conversation is open by then.
    pub(super) fn open_view(&self, db: &Store, root: &Path, r: &Record, chat: &waits::Origin) -> Result<SessionInfo, String> {
        let tab = approved_tab(db, root, r)?;
        let term = self.assistant.terminals().ok_or(NO_HOST)?;
        let title = format!("{} @{}", tab.agent, tab.machine);
        // Reuse and creation go through the same build-checked host transaction.
        let id = term.cloud_view(root.to_str().ok_or(FOLDER)?, &title, &tab.run).map_err(|err| open_host_error(&err))?;
        let session = format!("cloud-{}", tab.run);
        let expected_root = crate::assistant::norm_workspace(&root.to_string_lossy());
        let view = term.list().map_err(|err| open_host_error(&err))?.into_iter()
            .find(|s| s.id == id && s.alive && s.program == PROGRAM_CLOUD
                && crate::assistant::norm_workspace(&s.cwd) == expected_root
                && s.linked_session_id.as_ref() == Some(&session))
            .ok_or(NO_HOST)?;
        if self.assistant.internal_terminal(&view) { return Err(NO_HOST.into()); }
        let keys = crate::persistence::hidden::terminal_keys(&view);
        let memory = self.assistant.memory().ok_or(NO_HOST)?;
        if memory.hidden_agents().iter().any(|h| keys.contains(&h.session_id)) {
            return Err("Esa terminal está oculta. Vuelve a mostrarla antes de abrirla.".into());
        }
        // At rest until there is work to bring: they may do nothing there.
        self.after_view(term, id, r, chat.resting());
        Ok(view)
    }

    fn after_view(&self, term: Arc<dyn Terminals>, host: String, r: &Record, chat: waits::Origin) {
        let weak = self.me.get().cloned().unwrap_or_default();
        let (project, id) = (r.plan.run.project.clone(), r.id().to_owned());
        // One local listener per hosted terminal, even when it was opened twice.
        let Ok(ticket) = self.background.start("cloud_terminal", &format!("cloud:{host}"), "terminal de la nube", now_ms(), chat.chat_id()) else { return };
        // The list this goes to says that every row opens a turn when it ends (`background::Jobs::world_text`).
        ticket.step("abierta para el usuario: solo te abre un turno si trabaja en ella");
        let _ = std::thread::Builder::new().name("aether-cloud-terminal".into()).spawn(move || {
            let _ticket = ticket;
            let mut closed = false;
            let mut since = None;
            while weak.strong_count() > 0 {
                std::thread::sleep(Duration::from_secs(3));
                if !closed {
                    match term.list() {
                        Ok(list) if list.iter().any(|s| s.id == host && s.alive) => continue,
                        Ok(_) => { closed = true; }
                        Err(_) => continue,
                    }
                }
                let Some(engine) = weak.upgrade() else { break };
                let Ok(db) = engine.cloud_store() else { break };
                let Ok(r) = db.lookup(&project, &id) else { break };
                if !enabled(&db, &r) || r.phase != Phase::Ended || r.outcome != Some(Outcome::Passed) { break; }
                let link = engine.cloud_link();
                match query(&db, &r, &now_ms, &*link) {
                    Ok(v) if v.state == State::Running => { since = None; }
                    Ok(v) => {
                        if v.complete().is_none_or(|n| n <= deliver::visited(&db, &r)) { break; }
                        if let Some(origin) = Origin::of(&db, &id) {
                            if engine.cloud_resume(&db, &r, &origin.root, origin.branch, chat.awake(&weak)).is_ok() { break; }
                        }
                    }
                    Err(_) => {}
                }
                if since.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(1800) { break; }
            }
        });
    }
}
