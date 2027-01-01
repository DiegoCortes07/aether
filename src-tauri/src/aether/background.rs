//! Confirmed operations that can take minutes run on a thread of their own (chat-libre-segundo-plano S1): the reply to
//! the user's «sí» comes back at once, the chat answers anything meanwhile, and the outcome is said in the chat when the
//! operation ends. This module only keeps the list of what runs: what it is, on what, since when and where it is now.
//! Running it, auditing it and saying how it ended are `Aether::start_background`'s.

use super::clean;
use std::sync::{Arc, Mutex, PoisonError};

/// Most characters of the step a job says it is at.
const STEP_CHARS: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Job {
    pub(super) id: u64,
    /// The audit kind of the operation (`aether_worktrees_integrate`, …).
    pub(super) kind: &'static str,
    /// The repository it acts on: two jobs on the same target never run at once.
    pub(super) target: String,
    /// The operation in the user's words, as its question said it.
    pub(super) summary: String,
    pub(super) started_ms: u64,
    /// The chat that started it (`waits::Origin::chat_id`), where its end is told.
    pub(super) chat: u64,
    /// It shares its target with any other: a command, a check, a server.
    pub(super) free: bool,
    /// Where it is now, in the user's language; empty until it says.
    pub(super) step: String,
}

/// The jobs that run now. Cloned into each job's thread, which takes its row out when it ends (`Ticket`).
#[derive(Clone, Default)]
pub(super) struct Jobs {
    inner: Arc<Mutex<(u64, Vec<Job>)>>,
    pub(super) integrations: super::agent_integration::Tracker,
}

impl Jobs {
    /// Lists a new job, or says why not: something already runs on the same target (the same folder, however it is
    /// spelled: `same_folder`).
    pub(super) fn start(&self, kind: &'static str, target: &str, summary: &str, now: u64, chat: u64) -> Result<Ticket, String> {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        available(&inner.1, target, now)?;
        Ok(self.add(&mut inner, Job { id: 0, kind, target: target.to_owned(), summary: summary.to_owned(), started_ms: now, chat, free: false, step: String::new() }))
    }

    /// Lists a job that takes no turn: it runs beside whatever its target has, and holds back nothing.
    pub(super) fn list(&self, kind: &'static str, target: &str, summary: &str, now: u64, chat: u64) -> Ticket {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        self.add(&mut inner, Job { id: 0, kind, target: target.to_owned(), summary: summary.to_owned(), started_ms: now, chat, free: true, step: String::new() })
    }

    fn add(&self, inner: &mut (u64, Vec<Job>), job: Job) -> Ticket {
        inner.0 += 1;
        inner.1.push(Job { id: inner.0, ..job });
        Ticket { jobs: self.clone(), id: inner.0 }
    }

    pub(super) fn available(&self, target: &str, now: u64) -> Result<(), String> {
        available(&self.inner.lock().unwrap_or_else(PoisonError::into_inner).1, target, now)
    }

    pub(super) fn running(&self) -> Vec<Job> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner).1.clone()
    }

    fn set_step(&self, id: u64, step: &str) {
        if let Some(job) = self.inner.lock().unwrap_or_else(PoisonError::into_inner).1.iter_mut().find(|job| job.id == id) {
            job.step = clean(step, STEP_CHARS);
        }
    }

    fn end(&self, id: u64) {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner).1.retain(|job| job.id != id);
    }

    /// The section of the model's world that says what runs in the background, empty when nothing does. `alone`: whether
    /// the model gets a turn of its own when each ends (`Aether::goes_on_alone`). `here`: the chat that reads it.
    pub(super) fn world_text(&self, now: u64, alone: bool, here: u64) -> String {
        let jobs = self.running();
        if jobs.is_empty() {
            return String::new();
        }
        let ends = if alone {
            "When each ends you get a turn of your own with its outcome, before the user writes, and go on with what they asked: answer now without waiting for it"
        } else {
            "Their outcome is said in the chat when each ends, and you read it with the user's next message: never promise to come back on your own"
        };
        let mut text = format!(
            "\n## Background operations (running now)\nThe user asked for these and they run on their own thread: the chat stays free. {ends}; until then, say it is still running and where it is. Users can see chat processes and publications with /processes and stop a listed ID with /kill p1. Cancellation does not undo completed changes. Worktree integration cannot be interrupted part-way; a mission integrator can be stopped by the user with /stop-integrator. The target of one marked «takes its turn» cannot get another of those until it ends; the rest hold back nothing.\n",
        );
        for job in jobs {
            let step = if job.step.is_empty() { String::new() } else { format!(" · now: {}", job.step) };
            let turn = if job.free { "" } else { " · takes its turn" };
            let elsewhere = if job.chat == here { "" } else { " · started in another chat: its end is told there and opens no turn here" };
            text.push_str(&format!("- {} on {} («{}»), running for {}{step}{turn}{elsewhere}\n", job.kind, clean(&job.target, 200), clean(&job.summary, 200), elapsed(now.saturating_sub(job.started_ms))));
        }
        text
    }
}

/// A job's row while its thread runs: it says where the job is, and dropping it (the job ended, or its thread
/// panicked) takes the row out.
pub(super) struct Ticket {
    jobs: Jobs,
    id: u64,
}

impl Ticket {
    pub(super) fn step(&self, step: &str) {
        self.jobs.set_step(self.id, step);
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.jobs.end(self.id);
    }
}

fn available(jobs: &[Job], target: &str, now: u64) -> Result<(), String> {
    let Some(busy) = jobs.iter().find(|job| !job.free && same_folder(&job.target, target)) else { return Ok(()) };
    Err(format!(
        "ya hay una operación en segundo plano sobre {} («{}», desde hace {}); espera a que termine",
        clean(target, 160), clean(&busy.summary, 160), elapsed(now.saturating_sub(busy.started_ms)),
    ))
}

/// Whether two spellings name one folder: the same path once resolved (`C:/r`, `C:\r\`, `c:\r` and `\\?\C:\r` alike), or
/// the same text when either cannot be resolved.
fn same_folder(a: &str, b: &str) -> bool {
    let key = |path: &str| {
        let resolved = std::fs::canonicalize(path).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| path.to_owned());
        let text = resolved.trim_start_matches(r"\\?\").replace('\\', "/");
        let text = text.trim_end_matches('/');
        if cfg!(windows) { text.to_lowercase() } else { text.to_owned() }
    };
    a == b || key(a) == key(b)
}

/// «3 min 5 s», «40 s».
pub(super) fn elapsed(ms: u64) -> String {
    let secs = ms / 1000;
    match (secs / 3600, (secs / 60) % 60, secs % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, s) => format!("{m} min {s} s"),
        (h, m, _) => format!("{h} h {m} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_is_listed_while_its_ticket_lives_and_refuses_a_second_one_on_the_same_target() {
        let jobs = Jobs::default();
        let ticket = jobs.start("aether_worktrees_integrate", "C:/repo", "integrar [a, b]", 1_000, 1).unwrap();
        assert_eq!(jobs.running().len(), 1);
        let refused = jobs.start("aether_worktrees_integrate", "C:/repo", "otra vez", 66_000, 1).err().unwrap();
        assert!(refused.contains("ya hay una operación en segundo plano sobre C:/repo") && refused.contains("«integrar [a, b]»") && refused.contains("1 min 5 s"), "{refused}");
        let other = jobs.start("aether_git_publish", "C:/otro", "publicar", 2_000, 2).unwrap();
        ticket.step("verificando a");
        let world = jobs.world_text(61_000, true, 1);
        assert!(world.contains("## Background operations (running now)"), "{world}");
        // It only says that the model comes back where it does.
        assert!(world.contains("you get a turn of your own") && !world.contains("never promise"), "{world}");
        let window = jobs.world_text(61_000, false, 1);
        assert!(window.contains("never promise to come back on your own") && !window.contains("a turn of your own"), "{window}");
        assert!(world.contains("- aether_worktrees_integrate on C:/repo («integrar [a, b]»), running for 1 min 0 s · now: verificando a · takes its turn\n"), "{world}");
        // Nor does it come back to a chat that did not start it.
        assert!(world.contains("- aether_git_publish on C:/otro («publicar»), running for 59 s · takes its turn · started in another chat: its end is told there and opens no turn here\n"), "{world}");
        drop(ticket);
        assert_eq!(jobs.running().iter().map(|job| job.target.as_str()).collect::<Vec<_>>(), ["C:/otro"]);
        assert!(jobs.start("aether_worktrees_integrate", "C:/repo", "ahora sí", 70_000, 1).is_ok(), "the target is free again");
        drop(other);
    }

    #[test]
    fn a_command_is_listed_beside_whatever_its_folder_has_and_holds_back_nothing() {
        let jobs = Jobs::default();
        let first = jobs.list("aether_operation", "C:/repo", "npm run dev · repo", 1_000, 1);
        let _second = jobs.list("aether_operation", "C:/repo", "npm test · repo", 1_000, 1);
        assert!(jobs.available("C:/repo", 2_000).is_ok());
        let ticket = jobs.start("aether_worktrees_integrate", "C:/repo", "integrar", 2_000, 1).unwrap();
        let _third = jobs.list("aether_operation", "C:/repo", "git fetch · repo", 3_000, 1);
        assert!(jobs.start("aether_git_publish", "C:/repo", "publicar", 3_000, 1).err().unwrap().contains("«integrar»"), "the one that takes its turn holds it");
        let world = jobs.world_text(61_000, true, 1);
        assert!(world.contains("- aether_operation on C:/repo («npm test · repo»), running for 1 min 0 s\n"), "{world}");
        drop(ticket);
        assert!(jobs.available("C:/repo", 4_000).is_ok());
        first.step("p1");
        drop(first);
        assert_eq!(jobs.running().iter().map(|job| job.summary.as_str()).collect::<Vec<_>>(), ["npm test · repo", "git fetch · repo"]);
    }

    #[test]
    fn one_folder_spelled_two_ways_is_one_target() {
        let dir = std::env::temp_dir().join(format!("aether-background-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let plain = dir.to_string_lossy().into_owned();
        let other = format!("{}{}", plain.replace('\\', "/"), "/");
        let jobs = Jobs::default();
        let _ticket = jobs.start("aether_worktrees_integrate", &plain, "integrar", 0, 1).unwrap();
        assert!(jobs.start("aether_git_publish", &other, "publicar", 0, 1).is_err(), "{plain} and {other}");
        assert!(jobs.start("aether_git_publish", &format!("{plain}-otra"), "publicar", 0, 1).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_running_adds_nothing_to_the_world_and_a_panicking_job_still_leaves_the_list() {
        let jobs = Jobs::default();
        assert_eq!(jobs.world_text(5, true, 1), "");
        let ticket = jobs.start("aether_git_publish", "C:/r", "publicar", 0, 1).unwrap();
        let _ = std::thread::spawn(move || {
            let _ticket = ticket;
            panic!("boom");
        })
        .join();
        assert!(jobs.running().is_empty());
        assert_eq!((elapsed(0), elapsed(59_999), elapsed(3_600_000 + 120_000)), ("0 s".into(), "59 s".into(), "1 h 2 min".into()));
    }
}
