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
    explicit_selection: bool,
    note_version: u64,
}

impl JournalView {
    pub(super) fn forget(&mut self) {
        self.selected = None;
        self.explicit_selection = false;
        self.restore = false;
    }
    pub(super) fn pinned(&self) -> bool {
        self.selected.is_some()
    }
}

impl Viewer {
    pub(in crate::tui) fn open_preview(
        &mut self,
        roots: impl FnOnce() -> Vec<String> + Send + 'static,
    ) -> String {
        if self.hosted.is_some() || self.journal.selected.is_some() {
            return "La vista histórica o de terminal no permite abrir archivos ni páginas.".into();
        }
        if self.journal.pending.is_some() {
            return "Hay una consulta en curso.".into();
        }
        let Some(open) = live_test::preview_opener() else {
            return "No hay una vista local aprobada para abrir.".into();
        };
        let (tx, rx) = mpsc::channel();
        if std::thread::Builder::new()
            .name("live-preview".into())
            .spawn(move || {
                let _ = tx.send(open(roots()).map(|message| Reply {
                    message,
                    frame: None,
                }));
            })
            .is_err()
        {
            return "No se pudo solicitar la apertura.".into();
        }
        self.journal.pending = Some(rx);
        "Solicitando apertura…".into()
    }

    pub(in crate::tui) fn refresh_archive(&mut self, memory: impl FnOnce() -> Option<Arc<Memory>>) {
        let Some(id) = self.journal.selected else {
            return;
        };
        if !self.journal.explicit_selection && live_test::current_id().is_some() {
            self.journal.forget();
        } else if self.journal.pending.is_none()
            && self.journal.note_version != live_test::note_version()
        {
            self.journal.note_version = live_test::note_version();
            self.journal_command("refresh", &id.to_string(), memory());
        }
    }

    pub(in crate::tui) fn restore_if_empty(&mut self, memory: Option<Arc<Memory>>) {
        if self.open
            && self.snapshot.is_none()
            && self.journal.pending.is_none()
            && memory.is_some()
        {
            self.journal_command("latest", "", memory);
        }
    }

    pub(in crate::tui) fn journal_command(
        &mut self,
        verb: &str,
        text: &str,
        memory: Option<Arc<Memory>>,
    ) -> String {
        if self.journal.pending.is_some() {
            return "Espera a que termine la consulta anterior.".into();
        }
        if self.hosted.is_some() && verb == "note" {
            return "Esta terminal no es una corrida de prueba.".into();
        }
        let Some(memory) = memory else {
            return "La bitácora no está disponible.".into();
        };
        let id = if matches!(verb, "show" | "refresh") {
            match text.parse::<i64>() {
                Ok(n) if n > 0 => Some(n),
                _ => return "Uso: /live show <ID>.".into(),
            }
        } else if verb == "latest" {
            None
        } else {
            self.journal.selected.or_else(live_test::current_id)
        };
        if verb == "note" && text.trim().is_empty() {
            return "Uso: /live note <texto>.".into();
        }
        let showing = verb == "show";
        if showing || verb == "latest" {
            self.journal.explicit_selection = showing;
        }
        self.journal.note_version = live_test::note_version();
        let (verb, text) = (verb.to_owned(), text.to_owned());
        let (tx, rx) = mpsc::channel();
        self.journal.restore = true;
        let spawn = std::thread::Builder::new()
            .name("live-journal".into())
            .spawn(move || {
                let result = (|| {
                    if verb == "history" {
                        let runs = memory.live_recent_runs(20)?;
                        let message = if runs.is_empty() {
                            "Sin pruebas registradas.".into()
                        } else {
                            runs.iter()
                                .map(|r| format!("#{} · {} · {}", r.id, r.target, r.objective))
                                .collect::<Vec<_>>()
                                .join("\n")
                        };
                        return Ok(Reply {
                            message,
                            frame: None,
                        });
                    }
                    let run = memory
                        .live_run(id)?
                        .ok_or("No hay una prueba registrada.")?;
                    let id = run.header.id;
                    if verb == "note" {
                        let message = live_test::record_note(&memory, id, &text)?;
                        let updated = memory
                            .live_run(Some(id))?
                            .ok_or("No se encontró la prueba.")?;
                        return Ok(Reply {
                            message,
                            frame: Some((id, updated.summary())),
                        });
                    }
                    Ok(Reply {
                        message: if showing {
                            run.summary()
                        } else {
                            String::new()
                        },
                        frame: Some((id, run.summary())),
                    })
                })();
                let _ = tx.send(result);
            });
        if spawn.is_err() {
            return "No se pudo iniciar la consulta.".into();
        }
        self.journal.pending = Some(rx);
        if showing {
            self.open = true;
            self.hosted = None;
            self.journal.selected = None;
        }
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
                        if self.open
                            && self.hosted.is_none()
                            && (self.journal.explicit_selection
                                || Some(id) != live_test::current_id())
                        {
                            self.journal.selected = Some(id);
                            self.snapshot = Some(Snapshot {
                                summary,
                                screen: String::new(),
                                url: None,
                            });
                        }
                    }
                }
                reply.message
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn complete(view: &mut Viewer) -> String {
        let timeout = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            if let Some(text) = view.poll_journal() {
                return text;
            }
            assert!(
                std::time::Instant::now() < timeout,
                "background journal read timed out"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[test]
    fn live_test_history_shows_an_old_run_and_keeps_its_notes_off_the_new_run() {
        let db = Arc::new(Memory::open_in_memory().unwrap());
        let new = |goal: &str| {
            db.live_run_start(goal, "document", &[("Disponible", "review")])
                .unwrap()
        };
        // The viewer's process-local active run (in another test) may have its own database.
        for _ in 0..4 {
            new("Otra");
        }
        let id = new("Primera prueba");
        let latest = new("Segunda prueba");
        let mut view = Viewer::default();
        view.journal_command("show", &id.to_string(), Some(db.clone()));
        complete(&mut view);
        assert!(view
            .snapshot
            .as_ref()
            .unwrap()
            .summary
            .contains("Primera prueba"));
        view.journal_command("note", "Subir el contraste", Some(db.clone()));
        assert!(complete(&mut view).contains("guardada"));
        assert!(view
            .snapshot
            .as_ref()
            .unwrap()
            .summary
            .contains("Subir el contraste"));
        assert!(db.live_run(Some(latest)).unwrap().unwrap().notes.is_empty());
        assert!(view
            .open_preview(|| panic!("archived preview must not invoke opener"))
            .contains("histórica"));
        view.journal_command("history", "", Some(db));
        let history = complete(&mut view);
        assert!(history.contains("Primera prueba") && history.contains("Segunda prueba"));
    }
}
