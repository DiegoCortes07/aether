//! A visit never reopens the original receipt or authorizes an agent start.
//! An exited SSH process is a reason to ask, not evidence of remote success.
use super::*;
use crate::aether::compute::{continuity::Query, loss};
use crate::assistant::actions::Terminals;

const UNKNOWN: &str = "sin contacto: no se sabe si terminó la visita a la terminal";
const NO_HOST: &str = "no pude abrir la terminal. Si hay terminales de otra versión, ciérralas y vuelve a pedirla. El encargo sigue registrado";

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
        State::Running => Err("La terminal sigue abierta. Cuando salgas del agente traeré el resultado.".into()),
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

impl Aether {
    pub(super) fn cloud_terminal(&self, req: &Request) -> Result<String, String> {
        if req.agent.is_some() || req.task.is_some() || req.level.is_some() || req.machine.is_some() {
            return Err("para abrir una terminal indica solo la carpeta y, si hace falta, el id del encargo".into());
        }
        let mut db = self.cloud_store()?;
        let (root, project) = self.cloud_project_of(&mut db, given(&req.folder))?;
        let r = pick(&db, &project, given(&req.id), can_open, "no hay un agente con una terminal disponible en este proyecto")?;
        self.open_view(&db, &root, &r)?;
        if r.phase != Phase::Ended { let _ = self.cloud_resume(&r, &root, None); }
        Ok(format!("La terminal de {} @{} está en la lista del proyecto. Selecciona su fila y pulsa Intro.", r.agent_name(), r.plan.run.destination))
    }

    pub(super) fn open_view(&self, db: &Store, root: &Path, r: &Record) -> Result<(), String> {
        if !Origin::of(db, r.id()).is_some_and(|o| o.root == root) {
            return Err("no encontré la autorización del chat para abrir esa terminal. Para encargos manuales usa /llevar actividad <id> actualizar".into());
        }
        if !can_open(r) || !enabled(db, r) {
            return Err("ese encargo no tiene terminal. Actualiza el nodo con el instalador antes del siguiente encargo".into());
        }
        let target = continuity::bound_target(r)?;
        let machine = target.current(&db.conn, &r.plan.run)?;
        if machine.state != "active" || now_ms() >= r.plan.run.permit.deadline_ms {
            return Err("la máquina no está activa o se agotó el plazo del encargo".into());
        }
        let term = self.assistant.terminals().ok_or(NO_HOST)?;
        let session = format!("cloud-{}", r.id());
        let list = term.list().map_err(|_| NO_HOST)?;
        let host = if let Some(s) = list.iter().find(|s| s.alive && s.program == "cloud" && s.linked_session_id.as_ref() == Some(&session)) {
            s.id.clone()
        } else {
            let title = format!("{} @{}", r.agent_name(), machine.id);
            term.cloud_view(root.to_str().ok_or(FOLDER)?, &title, r.id()).map_err(|_| NO_HOST)?
        };
        self.after_view(term, host, r);
        Ok(())
    }

    fn after_view(&self, term: Arc<dyn Terminals>, host: String, r: &Record) {
        let weak = self.me.get().cloned().unwrap_or_default();
        let (project, id) = (r.plan.run.project.clone(), r.id().to_owned());
        // One local listener per hosted terminal, even when it was opened twice.
        let Ok(ticket) = self.background.start("cloud_terminal", &format!("cloud:{host}"), "terminal de la nube", now_ms()) else { return };
        let _ = std::thread::Builder::new().name("aether-cloud-terminal".into()).spawn(move || {
            let _ticket = ticket;
            let mut closed = false;
            let mut since = None;
            while weak.strong_count() > 0 {
                std::thread::sleep(Duration::from_secs(3));
                if !closed {
                    if term.list().is_ok_and(|list| list.iter().any(|s| s.id == host && s.alive)) { continue; }
                    closed = true;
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
                            if engine.cloud_resume(&r, &origin.root, origin.branch).is_ok() { break; }
                        }
                    }
                    Err(_) => {}
                }
                if since.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(1800) { break; }
            }
        });
    }
}
