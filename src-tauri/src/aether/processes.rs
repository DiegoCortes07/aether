//! Processes owned by this chat backend. Only the user-facing control path may request
//! termination. A displayed PID is metadata, never an argument to a system kill command.
use super::{background, clean, Aether};
use crate::opencode_process::{ManagedChild, TAIL_BYTES};
use std::{
    sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex, Weak},
    time::{Duration, Instant},
};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod git_tests;

mod command;
mod control;
mod git;
mod launch;
mod routing;
mod serving;
pub(super) use launch::Plan;
pub(super) use control::{Stop, STOP_TOOL};
pub(super) use routing::{delegate_on_failure, direct_tool, only_for_agents, requires_agent, routine_hint, NUDGE};
pub(super) const TOOL: &str = "project_process";
/// The last lines of a process the model reads, and the characters of each.
const OUTPUT_LINES: usize = 40;
const OUTPUT_LINE_CHARS: usize = 300;

/// Use the execution grammar itself so every supported build spelling gets the same destination check.
pub(super) fn is_build_command(line: &str) -> bool {
    command::Recipe::parse(line).is_ok_and(|recipe| recipe.kind == Kind::Build)
}

/// `tail` (`ManagedChild::tail`) in whole lines, without its colours.
fn whole_lines(tail: &str) -> Vec<String> {
    let mut lines = crate::terminal::protocol::strip_ansi(tail.as_bytes());
    // A full tail begins anywhere, maybe in the middle of a line.
    if tail.len() >= TAIL_BYTES && !lines.is_empty() { lines.remove(0); }
    lines
}

/// The end of `tail` in whole lines, with what looks like a credential masked.
fn last_lines(tail: &str) -> String {
    // The colours go first: a secret with one inside would not look like a secret.
    let masked = crate::assistant::redact(&whole_lines(tail).join("\n"));
    let mut last = masked.lines().rev().filter(|line| !line.trim().is_empty()).take(OUTPUT_LINES)
        .map(|line| clean(line, OUTPUT_LINE_CHARS)).collect::<Vec<_>>();
    last.reverse();
    last.join("\n")
}

/// `Wait` has no process: the chat waits for something (`waits::wait_for`), and its own thread looks at `stopping`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind { Server, Build, Git, Wait, Operation }

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Server => "servidor", Self::Build => "compilación", Self::Git => "Git",
            Self::Wait => "espera", Self::Operation => "operación",
        }
    }
}

#[derive(Default)]
struct Index {
    next: u64,
    closed: bool,
    // The worker owns the strong reference, so a finished or panicked job cannot stay listed.
    rows: Vec<Weak<Running>>,
}

#[derive(Default)]
pub(super) struct Registry(Mutex<Index>);

pub(super) struct Running {
    id: String,
    kind: Kind,
    title: String,
    conversation: Option<String>,
    since: Instant,
    pub(super) stop: Arc<AtomicBool>,
    child: Mutex<Option<ManagedChild>>,
}

impl Running {
    pub(super) fn id(&self) -> &str { &self.id }

    pub(super) fn controls(&self) -> String {
        format!("Proceso {} · /processes · /kill {}.", self.id, self.id)
    }

    pub(super) fn stopping(&self) -> bool { self.stop.load(Ordering::SeqCst) }

    /// Request cooperative cancellation. The worker that owns the child performs containment teardown.
    pub(super) fn stop(&self) { self.stop.store(true, Ordering::SeqCst); }

    fn row(&self) -> String {
        let pid = self.child.lock().unwrap().as_ref()
            .map(|child| format!(" · PID {}", child.id())).unwrap_or_default();
        self.row_with(&pid)
    }

    /// `row` with `pid` in its place; empty for the model, which has no use for one.
    fn row_with(&self, pid: &str) -> String {
        let elapsed = background::elapsed(self.since.elapsed().as_millis() as u64);
        let phase = if self.stopping() { "deteniendo" } else { self.kind.label() };
        format!("{} · {phase} · {}{pid} · {elapsed} · /kill {}", self.id, self.title, self.id)
    }

    /// The end of what it wrote, for the model of the chat that started it. Never of Git, which can name private remotes. The
    /// card says so before it starts (`Plan::consequences`).
    fn output(&self) -> String {
        if self.kind == Kind::Git { return String::new(); }
        last_lines(&self.child.lock().unwrap().as_ref().map(ManagedChild::tail).unwrap_or_default())
    }

    /// `output` once it ended: its last lines may still be on their way for a moment.
    fn last_words(&self) -> String {
        for _ in 0..40 {
            if self.child.lock().unwrap().as_ref().is_none_or(ManagedChild::drained) { break; }
            std::thread::sleep(Duration::from_millis(25));
        }
        self.output()
    }

    // Only used by local /processes detail: this one never enters a tool result, audit or model prompt.
    fn detail(&self) -> String {
        let row = self.row();
        if self.kind == Kind::Git { return row; }
        let raw = self.child.lock().unwrap().as_ref().map(ManagedChild::tail).unwrap_or_default();
        let mut lines = crate::assistant::redact(&raw).lines().rev().take(12)
            .map(|line| clean(line, 240)).collect::<Vec<_>>();
        lines.reverse();
        if lines.is_empty() { row } else { format!("{row}\n{}", lines.join("\n")) }
    }

    fn terminate(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(child) = self.child.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
            let _ = child.terminate();
        }
    }

    /// Owned by a worker, not the chat turn. Chat cancellation must not silently
    /// stop a server when its launch turn or a later unrelated turn ends.
    /// `ready` hears once that a server answers (`serving`), while it goes on running.
    fn wait(&self, observed: &mut super::activity::Outcome, ready: impl FnOnce(&str)) -> Result<String, String> {
        use super::activity::Outcome;
        let mut ready = (self.kind == Kind::Server).then_some(ready);
        let mut seen = None;
        loop {
            let tail = {
                let mut slot = self.child.lock().unwrap();
                let child = slot.as_mut().ok_or("sin proceso asociado")?;
                if self.stopping() {
                    child.terminate().map_err(|_| "no pude confirmar el cierre de todo el proceso")?;
                    *observed = Outcome::Cancelled;
                    return Err("cancelado por el usuario".into());
                }
                if let Some(status) = child.try_wait().map_err(|_| "no pude leer el estado del proceso")? {
                    *observed = if status.success() { Outcome::Succeeded } else { Outcome::Failed };
                    if status.success() { return Ok("terminó correctamente".into()); }
                    return Err(status.code().map(|code| format!("terminó con código {code}"))
                        .unwrap_or_else(|| "se interrumpió".into()));
                }
                ready.is_some().then(|| child.tail())
            };
            let state = tail.and_then(|tail| serving::state(&tail));
            // Told when two looks agree: a line may come in pieces, and the address right after «ready in».
            if state.is_some() && state == seen && !self.stopping() {
                if let (Some(ready), Some(state)) = (ready.take(), &state) { ready(state); }
            }
            seen = state;
            std::thread::sleep(Duration::from_millis(80));
        }
    }
}

impl Registry {
    pub(super) fn register(&self, kind: Kind, title: String, child: Option<ManagedChild>) -> Result<Arc<Running>, String> {
        self.register_for(kind, title, child, None)
    }

    pub(super) fn register_for(&self, kind: Kind, title: String, child: Option<ManagedChild>, conversation: Option<String>) -> Result<Arc<Running>, String> {
        let mut index = self.0.lock().unwrap();
        if index.closed { return Err("el chat se está cerrando".into()); }
        index.rows.retain(|row| row.strong_count() > 0);
        index.next += 1;
        let task = Arc::new(Running {
            id: format!("p{}", index.next), kind, title: clean(&title, 240), conversation, since: Instant::now(),
            stop: Arc::new(AtomicBool::new(false)), child: Mutex::new(child),
        });
        index.rows.push(Arc::downgrade(&task));
        Ok(task)
    }

    fn live(&self) -> Vec<Arc<Running>> {
        self.0.lock().unwrap().rows.iter().filter_map(Weak::upgrade).collect()
    }


    fn shutdown(&self) {
        let live = {
            let mut index = self.0.lock().unwrap_or_else(|p| p.into_inner());
            index.closed = true;
            index.rows.iter().filter_map(Weak::upgrade).collect::<Vec<_>>()
        };
        for task in live { task.terminate(); }
    }

    fn list(&self) -> String {
        let rows = self.live().into_iter().map(|job| job.row()).collect::<Vec<_>>();
        if rows.is_empty() { return "No hay procesos del chat en ejecución.".into(); }
        format!("Procesos del chat:\n{}", rows.join("\n"))
    }

    /// `list` and `detail` for the model (`background_status`): what a job wrote goes only as `Running::output` gives it.
    pub(super) fn report(&self, id: Option<&str>) -> Result<String, String> {
        let live = self.live();
        let Some(id) = id.map(str::trim).filter(|id| !id.is_empty()) else {
            let rows = live.iter().map(|job| job.row_with("")).collect::<Vec<_>>();
            return Ok(if rows.is_empty() { "No hay nada en marcha en este chat.".into() } else { rows.join("\n") });
        };
        let job = live.iter().find(|job| job.id == id).ok_or_else(|| format!(
            "No hay nada en marcha con el identificador {}. Usa background_status sin id para ver la lista.", clean(id, 40)))?;
        let row = job.row_with("");
        if matches!(job.kind, Kind::Git | Kind::Wait | Kind::Operation) { return Ok(row); }
        let output = job.output();
        if output.is_empty() { return Ok(format!("{row}\nTodavía no escribió nada.")); }
        Ok(output.lines().fold(row, |report, line| format!("{report}\n  | {line}")))
    }

    fn control(&self, text: &str) -> Option<String> {
        let text = text.trim();
        if text.contains(['\r', '\n']) { return None; }
        let folded = super::investigation_intent::fold(text);
        let request = folded.trim_matches(['¿', '?', '¡', '!', '.', ' ']);
        let request = request.strip_prefix("por favor, ").or_else(|| request.strip_prefix("por favor ")).unwrap_or(request);
        let request = request.strip_suffix(", por favor").or_else(|| request.strip_suffix(" por favor")).unwrap_or(request);
        let mut words = request.split_whitespace();
        let (verb, subject) = (words.next()?, words.collect::<Vec<_>>().join(" "));
        let subject = subject.as_str();
        let inspect = matches!(verb, "/processes" | "/procesos");
        // With nothing of the chat running, those words are about the PC: the model answers them (`pc_status`).
        if inspect && subject.is_empty() || !self.live().is_empty() && matches!(request,
            "procesos" | "lista los procesos" | "lista procesos" | "que procesos estan activos" |
            "que procesos hay" | "muestra los procesos" | "procesos activos" | "list processes") {
            return Some(self.list());
        }
        let stop = matches!(verb, "mata" | "deten" | "para" | "apaga" | "cancela" | "kill" | "stop" | "cancel");
        if !inspect && verb != "/kill" && !stop { return None; }
        let server = stop && matches!(subject, "servidor" | "el servidor" | "server" | "the server");
        let id = ["el proceso ", "proceso ", "the process ", "process "].iter()
            .find_map(|p| subject.strip_prefix(p)).unwrap_or(subject);
        if !server && !id.strip_prefix('p').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
            return (inspect || verb == "/kill").then(|| "Usa /processes para ver los identificadores, /processes p1 para ver la salida o /kill p1 para detenerlo.".into());
        }
        let targets = self.live().into_iter()
            .filter(|job| if server { job.kind == Kind::Server } else { job.id == id }).collect::<Vec<_>>();
        Some(match targets.as_slice() {
            [] if server => "No hay servidores del chat en ejecución.".into(),
            [] => format!("No hay un proceso activo con el identificador {id}. Usa /processes."),
            [job] if inspect => job.detail(),
            [job] => {
                job.stop();
                let (stopping, note) = match job.kind {
                    Kind::Git | Kind::Operation => ("Deteniendo", " Los cambios ya aplicados no se deshacen."),
                    Kind::Wait => ("Dejo de esperar:", ""),
                    Kind::Server | Kind::Build => ("Deteniendo", ""),
                };
                format!("{stopping} {} · {}.{note}", job.id, job.title)
            }
            _ => format!("Hay varios servidores. Elige cuál detener:\n{}", targets.iter()
                .map(|job| job.row()).collect::<Vec<_>>().join("\n")),
        })
    }
}

impl Drop for Registry {
    fn drop(&mut self) { self.shutdown(); }
}

impl Aether {
    /// Direct user input only. This deliberately is not a model-callable kill tool.
    pub(crate) fn process_control(&self, text: &str) -> Option<String> {
        if let Some(reply) = self.console_control(text) { return Some(reply); }
        let answer = self.processes.control(text);
        for job in self.processes.live().iter().filter(|job| job.stopping()) { self.waits.withdraw(job.id()); }
        answer
    }

    /// «Para todo»: each job of this chat is asked to stop as `/kill` does, and none of them comes back with news.
    pub(super) fn stop_jobs(&self) -> Vec<String> {
        let live = self.processes.live();
        let mut asked = Vec::new();
        for job in live {
            if !job.stopping() { asked.push(format!("{} · {}", job.id, job.title)); }
            job.stop();
            self.waits.withdraw(job.id());
        }
        asked
    }

    pub(crate) fn process_indicator(&self) -> Option<String> {
        let live = self.processes.live();
        let first = live.first()?;
        Some(if live.len() == 1 {
            format!("{} {} · /processes", first.id, if first.stopping() { "deteniendo" } else { first.kind.label() })
        } else { format!("{} procesos · /processes", live.len()) })
    }

    pub(crate) fn shutdown_processes(&self) {
        self.close_waits();
        self.processes.shutdown();
    }
}
