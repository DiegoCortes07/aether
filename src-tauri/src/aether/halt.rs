//! «Para todo», typed or from `/autonomy stop`: what runs is stopped and what runs in the background pauses. It changes
//! no saved setting. Only the user's own words reach it, never a tool of the model.
use super::{orders::Command, questionnaire, Aether};
use std::sync::atomic::Ordering;

/// Jobs or integrations named one by one; the rest are counted.
const NAMED: usize = 5;

/// What one «para todo» stopped, to say it.
#[derive(Default)]
struct Stopped {
    question: bool,
    jobs: Vec<String>,
    deferred: usize,
    integrators: usize,
    pipelines: usize,
    workbenches: usize,
    orders: usize,
    /// What goes on, with why.
    left: Vec<String>,
}

impl Aether {
    /// Stops the turn, the jobs of this chat and what goes on alone, and says what it stopped. `turn`: one was running
    /// when the user asked; it may be over by now. Blocking: a tick in course finishes first.
    pub(crate) fn stop_everything(&self, turn: bool) -> String {
        let turn = turn || self.turn.try_lock().is_err();
        self.stop_work().text(turn)
    }

    #[cfg(test)]
    pub(super) fn stop_all(&self) { let _ = self.stop_work(); }

    fn stop_work(&self) -> Stopped {
        let mut done = Stopped::default();
        self.native_console.revoke();
        self.computer.revoke();
        self.pilot.close();
        self.stop.store(true, Ordering::SeqCst);
        self.assistant.cancel();
        // What can stop now does not wait for the ticks below, which may be starting an agent.
        done.jobs = self.stop_jobs();
        if let Some(memory) = self.assistant.memory() {
            match memory.orders_command_all(&Command::Pause, crate::collector::now_ms()) {
                Ok(paused) => done.orders = paused,
                Err(why) => done.left.push(format!("no pude pausar los encargos: {why}")),
            }
        }
        // A pipeline tick in progress finishes first, so none launches between the stop and the pause below.
        let pipelines = self.pipelines.hold();
        let workbenches = self.workbenches.hold();
        // Again: a turn that began while it waited is stopped too.
        self.stop.store(true, Ordering::SeqCst);
        self.epoch.fetch_add(1, Ordering::SeqCst);
        self.mission_epoch.fetch_add(1, Ordering::SeqCst);
        done.pipelines = self.pause_pipelines_for_stop();
        done.workbenches = self.pause_workbenches_for_stop();
        drop(workbenches);
        drop(pipelines);
        match self.scheduled.cancel_all("detenido por «parar todo»") {
            Ok(cancelled) => done.deferred = cancelled.len(),
            Err(why) => done.left.push(format!("no pude cancelar las integraciones en espera: {why}")),
        }
        done.integrators = self.active_integrators();
        self.stop_integrators();
        // And what began meanwhile.
        done.jobs.extend(self.stop_jobs());
        done.left.extend(self.background.running().into_iter().filter(|job| job.kind != super::resolve::AUDIT).map(|job| format!("{} (no se corta a la mitad)", job.summary)));
        // After everything that may still leave news on its way to stopping.
        self.waits.stop();
        done.question = self.take_pending().is_some() | self.close_form(questionnaire::DISCARDED);
        self.drop_backlog();
        self.state("parado");
        done
    }
}

fn count(n: usize, one: &str, many: &str) -> Option<String> {
    match n { 0 => None, 1 => Some(format!("1 {one}")), n => Some(format!("{n} {many}")) }
}

impl Stopped {
    fn text(&self, turn: bool) -> String {
        let mut stopped: Vec<String> = Vec::new();
        if turn { stopped.push("el turno en curso".into()); }
        if self.question && !turn { stopped.push("la pregunta abierta".into()); }
        stopped.extend(self.jobs.iter().take(NAMED).cloned());
        stopped.extend(count(self.jobs.len().saturating_sub(NAMED), "proceso más", "procesos más"));
        stopped.extend(count(self.deferred, "integración en espera", "integraciones en espera"));
        stopped.extend(count(self.integrators, "integrador", "integradores"));
        let paused: Vec<String> = [count(self.workbenches + self.orders, "encargo", "encargos"), count(self.pipelines, "pipeline", "pipelines")].into_iter().flatten().collect();
        let mut lines = Vec::new();
        if !stopped.is_empty() { lines.push(format!("Detenido: {}.", stopped.join("; "))); }
        if !paused.is_empty() { lines.push(format!("En pausa: {}.", paused.join(" y "))); }
        if lines.is_empty() { lines.push("No había nada en marcha.".into()); }
        if !self.left.is_empty() { lines.push(format!("Sigue: {}.", self.left.join("; "))); }
        lines.join("\n")
    }
}
