//! A visit never reopens the original receipt or authorizes an agent start.
//! An exited SSH process is a reason to ask, not evidence of remote success.
use super::*;
use crate::aether::compute::{attach, continuity::Query, loss, store::History, CloudTab};
use crate::terminal::protocol::{SessionInfo, PROGRAM_CLOUD};
use crate::assistant::actions::Terminals;

/// No outcome yet: the listener of the terminal (`after_view`) brings the work once the person leaves it.
pub(super) const OPEN: &str = "La terminal sigue abierta. Cuando salgas del agente traeré el resultado; si lo quieres ahora, pídeme los cambios actuales: no hace falta cerrarla.";
const UNKNOWN: &str = "sin contacto: no se sabe si terminó la visita a la terminal";
const NO_HOST: &str = "no pude abrir la terminal. Vuelve a pedirla; el encargo sigue registrado";
/// How long an opening waits for the agent to show before saying that it still connects, and how often it looks.
const OPENING: Duration = if cfg!(test) { Duration::from_millis(60) } else { Duration::from_secs(5) };
const LOOK: Duration = if cfg!(test) { Duration::from_millis(5) } else { Duration::from_millis(150) };
/// How often the listener of an open view looks at it.
const LISTEN: Duration = Duration::from_secs(3);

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

/// What an explicit request for the changes of `r` may bring right now, without waiting for the agent to leave:
/// `Some(None)` an agent still at work, `Some(Some(n))` the terminal visit `n` that is still open. Only a chat approval
/// with a terminal covers it. Never called by a listener or a status: someone has to ask.
pub(super) fn live(db: &Store, r: &Record, io: &Io<'_>) -> Option<Option<u64>> {
    if !enabled(db, r) { return None; }
    match r.phase {
        Phase::Active => continuity::live_target(r).ok().map(|_| None),
        Phase::Ended if r.outcome == Some(Outcome::Passed) => {
            let visit = query(db, r, io.now, io.request).ok()?;
            (visit.state == State::Running && visit.visit > 0).then_some(Some(visit.visit))
        }
        _ => None,
    }
}

pub(super) fn can_open(r: &Record) -> bool {
    r.agent().is_some() && !r.stop_requested && (r.phase == Phase::Active || continuity::result_target(r).is_ok())
}

fn shows(term: &dyn Terminals, id: &str) -> bool {
    term.screen(id).is_ok_and(|rows| attach::shows_agent(&rows))
}

/// Why a view closed without showing the agent.
fn closed(code: Option<i64>) -> String {
    match code {
        Some(0) => "la máquina cerró la visita sin mostrar al agente, que quizá ya se detuvo".into(),
        Some(code) => attach::reason(code).map_or_else(|| format!("la vista se cerró con el código {code}"), str::to_owned),
        None => "la vista se cerró sin mostrar al agente".into(),
    }
}

/// Waits a moment for the agent to show in `view`; `false` when it still connects. The error is why the view closed.
fn opened(term: &dyn Terminals, mut view: SessionInfo) -> Result<bool, String> {
    let start = Instant::now();
    while view.alive {
        if shows(term, &view.id) { return Ok(true); }
        if start.elapsed() >= OPENING { return Ok(false); }
        std::thread::sleep(LOOK);
        // A host that does not answer for a moment says nothing about the view.
        let Ok(list) = term.list() else { continue };
        match list.into_iter().find(|s| s.id == view.id) {
            Some(now) => view = now,
            None => { (view.alive, view.exit_code) = (false, None); }
        }
    }
    Err(format!("no pude abrir la terminal: {}. El encargo sigue registrado.", closed(view.exit_code)))
}

/// Follows a view until it closes. The text is what is left to tell: why it closed without ever showing the agent.
fn follow_view(term: &dyn Terminals, id: &str, mut shown: bool, every: Duration, going: impl Fn() -> bool) -> Option<String> {
    while going() {
        std::thread::sleep(every);
        let Ok(list) = term.list() else { continue };
        match list.into_iter().find(|s| s.id == id) {
            Some(view) if view.alive => shown = shown || shows(term, id),
            Some(view) => return (!shown).then(|| closed(view.exit_code)),
            // The user took it off the list.
            None => return None,
        }
    }
    None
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
    /// Read the assignment, not a terminal transcript. A run may have no terminal,
    /// or its lease may have ended; neither case requires reconnecting to the VM.
    pub(crate) fn cloud_handoff(&self, tab: &CloudTab) -> Result<crate::aether::SentRequest, String> {
        const MISSING: &str = "No se encontró un handoff para este agente de la nube.";
        if !attach::valid_run(&tab.run) { return Err(MISSING.into()); }
        let db = self.cloud_store()?;
        let origin = Origin::of(&db, &tab.run).filter(|o| o.root == tab.root).ok_or(MISSING)?;
        if self.compute_folder(origin.root.to_str().ok_or(MISSING)?)? != origin.root { return Err(MISSING.into()); }
        let r = db.exact_run(&tab.run).map_err(|_| MISSING)?;
        if r.id() != tab.run || r.phase == Phase::Proposed || r.agent().is_none()
            || r.agent_name() != tab.agent || r.plan.run.destination != tab.machine {
            return Err(MISSING.into());
        }
        let text = match origin.handoff_sha {
            Some(digest) => {
                if !continuity::in_workspace(&r, &origin.root) { return Err(MISSING.into()); }
                let path = Origin::handoff_path(&db, r.id());
                let bytes = crate::aether::compute::private::read(&path, aether_run::agent::MAX_HANDOFF_BYTES as u64)?;
                if aether_run::sha256(&bytes) != digest { return Err(MISSING.into()); }
                String::from_utf8(bytes).map_err(|_| MISSING)?
            }
            // Older runs predate local Markdown copies, but still have the approved assignment.
            None => continuity::handoff(&r, &origin.root, origin.branch)?,
        };
        Ok(crate::aether::SentRequest {
            title: format!("Handoff · {} @{} ({:.8})", tab.agent, tab.machine, r.id()),
            text: crate::assistant::redact(&text),
        })
    }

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
        // A radar row is only a hint. Never resolve a project from an event-supplied path.
        let origin = Origin::of(&db, &tab.run).filter(|o| o.root == tab.root).ok_or(NO_HOST)?;
        let (root, project) = self.cloud_project_of(&mut db, origin.root.to_str())?;
        let r = db.lookup(&project, &tab.run)?;
        if approved_tab(&db, &root, &r)? != *tab { return Err(NO_HOST.into()); }
        // A key of theirs, whatever turn runs meanwhile: it is of no order.
        let chat = self.open_chat();
        let (view, _) = self.open_view(&db, &root, &r, &chat)?;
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
        let chat = self.origin().taking_up();
        let (_, shown) = self.open_view(&db, &root, &r, &chat)?;
        if r.phase != Phase::Ended { let _ = self.cloud_resume(&db, &r, &root, None, chat); }
        let (agent, machine) = (r.agent_name(), &r.plan.run.destination);
        Ok(if shown {
            format!("La terminal de {agent} @{machine} está en la lista del proyecto. Selecciona su fila y pulsa Intro.")
        } else {
            format!("La terminal de {agent} @{machine} sigue conectando; su fila ya está en la lista del proyecto. Si no llega a abrirse, te diré aquí por qué.")
        })
    }

    /// The view of `r`, new or the one it already has, and whether the agent shows in it. `false`: it still connects, and
    /// its listener says here why if it never opens. What the person does in the terminal comes back to `chat`, whatever conversation is open by then.
    pub(super) fn open_view(&self, db: &Store, root: &Path, r: &Record, chat: &waits::Origin) -> Result<(SessionInfo, bool), String> {
        let tab = approved_tab(db, root, r)?;
        let term = self.assistant.terminals().ok_or(NO_HOST)?;
        let title = format!("{} @{}", tab.agent, tab.machine);
        let id = term.cloud_view(root.to_str().ok_or(FOLDER)?, &title, &tab.run).map_err(|err| open_host_error(&err))?;
        let session = format!("cloud-{}", tab.run);
        let expected_root = crate::assistant::norm_workspace(&root.to_string_lossy());
        let view = term.list().map_err(|err| open_host_error(&err))?.into_iter()
            .find(|s| s.id == id && s.program == PROGRAM_CLOUD
                && crate::assistant::norm_workspace(&s.cwd) == expected_root
                && s.linked_session_id.as_ref() == Some(&session))
            .ok_or(NO_HOST)?;
        if self.assistant.internal_terminal(&view) { return Err(NO_HOST.into()); }
        let keys = crate::persistence::hidden::terminal_keys(&view);
        let memory = self.assistant.memory().ok_or(NO_HOST)?;
        if memory.hidden_agents().iter().any(|h| keys.contains(&h.session_id)) {
            return Err("Esa terminal está oculta. Vuelve a mostrarla antes de abrirla.".into());
        }
        let shown = opened(&*term, view.clone())?;
        // At rest until there is work to bring: they may do nothing there.
        self.after_view(term, id, r, shown, chat.resting());
        Ok((view, shown))
    }

    fn after_view(&self, term: Arc<dyn Terminals>, host: String, r: &Record, shown: bool, chat: waits::Origin) {
        let weak = self.me.get().cloned().unwrap_or_default();
        let conversation = self.conversation_key();
        let name = format!("{} @{}", r.agent_name(), r.plan.run.destination);
        let (project, id) = (r.plan.run.project.clone(), r.id().to_owned());
        // One local listener per hosted terminal, even when it was opened twice.
        let Ok(ticket) = self.background.start("cloud_terminal", &format!("cloud:{host}"), "terminal de la nube", now_ms(), chat.chat_id()) else { return };
        // The list this goes to says that every row opens a turn when it ends (`background::Jobs::world_text`).
        ticket.step("abierta para el usuario: solo te abre un turno si trabaja en ella");
        let _ = std::thread::Builder::new().name("aether-cloud-terminal".into()).spawn(move || {
            let _ticket = ticket;
            let why = follow_view(&*term, &host, shown, LISTEN, || weak.strong_count() > 0);
            // The row of a view that ended leaves the list, so its reason is told here.
            if let (Some(why), Some(engine)) = (why, weak.upgrade()) {
                let text = format!("No pude abrir la terminal de {name}: {why}. El encargo sigue registrado.");
                Aether::emit_background_notice(&weak, &engine.sink, conversation.as_deref(), text);
            }
            let mut since = None;
            while let Some(engine) = weak.upgrade() {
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
                // Waiting must not keep the engine alive.
                drop(engine);
                std::thread::sleep(LISTEN);
            }
        });
    }
}
