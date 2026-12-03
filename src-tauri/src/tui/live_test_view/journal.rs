//! Database requests are independent of the chat turn and never run on the render thread.
use super::{Snapshot, Viewer};
use crate::{live_test, persistence::Memory};
use std::sync::{mpsc, Arc};

struct Reply {
    message: String,
    frame: Option<(i64, String)>,
}

#[derive(Default)]
pub(super) struct JournalView {
    pending: Option<mpsc::Receiver<Result<Reply, String>>>,
    selected: Option<i64>,
    restore: bool,
}

impl JournalView {
    pub(super) fn forget(&mut self) { self.selected = None; self.restore = false; }
    pub(super) fn pinned(&self) -> bool { self.selected.is_some() }
}

impl Viewer {
    pub(in crate::tui) fn restore_if_empty(&mut self, memory: Option<Arc<Memory>>) {
        if self.open && self.snapshot.is_none() && self.journal.pending.is_none() && memory.is_some() {
            self.journal_command("latest", "", memory);
        }
    }

    pub(in crate::tui) fn journal_command(&mut self, verb: &str, text: &str, memory: Option<Arc<Memory>>) -> String {
        if self.journal.pending.is_some() { return "Espera a que termine la consulta anterior.".into(); }
        if self.hosted.is_some() && verb == "note" { return "Esta terminal no es una corrida de prueba.".into(); }
        let Some(memory) = memory else { return "La bitácora no está disponible.".into() };
        let id = if verb == "show" {
            match text.parse::<i64>() { Ok(n) if n > 0 => Some(n), _ => return "Uso: /live show <ID>.".into() }
        } else if verb == "latest" { None } else { self.journal.selected.or_else(live_test::current_id) };
        if verb == "note" && text.trim().is_empty() { return "Uso: /live note <texto>.".into(); }
        let showing = verb == "show";
        let (verb, text) = (verb.to_owned(), text.to_owned());
        let (tx, rx) = mpsc::channel();
        self.journal.restore = true;
        let spawn = std::thread::Builder::new().name("live-journal".into()).spawn(move || {
            let result = (|| {
                if verb == "history" {
                    let runs = memory.live_recent_runs(20)?;
                    let message = if runs.is_empty() { "Sin pruebas registradas.".into() } else {
                        runs.iter().map(|r| format!("#{} · {} · {}", r.id, r.target, r.objective)).collect::<Vec<_>>().join("\n")
                    };
                    return Ok(Reply { message, frame: None });
                }
                let run = memory.live_run(id)?.ok_or("No hay una prueba registrada.")?;
                let id = run.header.id;
                if verb == "note" {
                    let message = live_test::record_note(&memory, id, &text)?;
                    let updated = memory.live_run(Some(id))?.ok_or("No se encontró la prueba.")?;
                    return Ok(Reply { message, frame: Some((id, updated.summary())) });
                }
                Ok(Reply { message: format!("Prueba #{id}. Usa /live close para volver."), frame: Some((id, run.summary())) })
            })();
            let _ = tx.send(result);
        });
        if spawn.is_err() { return "No se pudo iniciar la consulta.".into(); }
        self.journal.pending = Some(rx);
        if showing { self.open = true; self.hosted = None; self.journal.selected = None; }
        "Consultando la bitácora…".into()
    }

    pub(in crate::tui) fn poll_journal(&mut self) -> Option<String> {
        let result = match self.journal.pending.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(_) => Err("Se interrumpió la consulta de la bitácora.".into()),
        };
        self.journal.pending = None;
        Some(match result {
            Err(reason) => reason,
            Ok(reply) => {
                if self.journal.restore {
                    if let Some((id, summary)) = reply.frame {
                        if self.open && self.hosted.is_none() && Some(id) != live_test::current_id() {
                            self.journal.selected = Some(id);
                            self.snapshot = Some(Snapshot { summary, screen: String::new(), url: None });
                        }
                    }
                }
                reply.message
            }
        })
    }
}
