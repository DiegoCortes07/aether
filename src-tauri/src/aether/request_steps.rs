//! The steps of the request in course as its model lists them, and how many of them are behind (`propose_tasks`). It is what
//! the user sees of them, and what lets the model say only «two are done» instead of the whole list again. What is still
//! owed to the user is another thing: the plan of the turn (`backlog`).
use super::backlog::{self, StepKind};

/// The calls that work before a request without a list is asked for one, and the ones a step may take before the model is
/// reminded to count it.
const UNLISTED: usize = 4;
const LONG: usize = 6;

const LIST_THEM: &str = "[AETHER: el usuario no ve tus pasos. Si su petición te toma tres o más, llama ahora a propose_tasks con todos en «tasks» y en «done» cuántos ya hiciste.]";

#[derive(Debug, Default)]
pub(super) struct Listed {
    /// The request they are of: another one starts without any.
    request: String,
    /// As the model wrote them, which is how it counts them.
    written: Vec<String>,
    done: usize,
    /// The calls that worked since it last said something of them.
    worked: usize,
}

/// The steps that are somebody's work, and how many of the first ones are behind.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Told { pub(super) steps: Vec<String>, pub(super) done: usize }

impl Listed {
    /// The model says something of the steps of `request`: all of them, how many are behind, or both.
    pub(super) fn tell(&mut self, request: &str, tasks: Option<Vec<String>>, done: Option<usize>) -> Result<Told, &'static str> {
        let same = self.request == request;
        let (written, done) = match (tasks, done) {
            (Some(tasks), Some(done)) => (tasks, done),
            (Some(tasks), None) if same => self.again(tasks),
            (Some(tasks), None) => (tasks, 0),
            (None, Some(done)) if same && !self.written.is_empty() => (self.written.clone(), done),
            (None, Some(_)) => return Err("todavía no hay lista de esta petición: manda en «tasks» todos sus pasos"),
            (None, None) => return Err("«tasks» debe ser una lista de textos"),
        };
        *self = Self { request: request.to_owned(), done: done.min(written.len()), written, worked: 0 };
        Ok(self.told())
    }

    /// A list without a count after another one. Only its end: what came before is done. The same one: it stands. Another
    /// one: it is about what is left, after what was done.
    fn again(&self, tasks: Vec<String>) -> (Vec<String>, usize) {
        let own = &self.written;
        if own.ends_with(&tasks) { return (own.clone(), self.done.max(own.len() - tasks.len())); }
        let behind = &own[..self.done];
        if tasks.starts_with(behind) { return (tasks, self.done); }
        ([behind, &tasks[..]].concat(), self.done)
    }

    fn told(&self) -> Told {
        let steps = |written: &[String]| backlog::clean_steps(written.iter().cloned());
        Told { done: steps(&self.written[..self.done]).len(), steps: steps(&self.written) }
    }

    /// A call of `request` worked. What the model has to be told of its list after it, once for each step.
    pub(super) fn worked(&mut self, request: &str) -> Option<String> {
        if self.request != request { *self = Self { request: request.to_owned(), ..Self::default() }; }
        self.worked += 1;
        let told = self.told();
        if told.steps.is_empty() { return (self.worked == UNLISTED).then(|| LIST_THEM.to_owned()); }
        let step = told.steps.get(told.done).filter(|_| self.worked == LONG)?;
        Some(format!("[AETHER: el usuario te ve en el paso «{step}». Si ya lo terminaste, llama a propose_tasks solo con «done»: {}.]", self.done + 1))
    }

    /// Whether only the last step of `request` is left by the model's own count, so that the answer that ends the turn is
    /// the end of that one too. An action that had no call is not done with words.
    pub(super) fn ends_with_the_answer(&self, request: &str) -> bool {
        let told = self.told();
        self.request == request && self.done > 0 && told.done + 1 == told.steps.len()
            && (self.worked > 0 || told.steps.last().is_some_and(|step| backlog::classify_step(step) != StepKind::Action))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THREE: [&str; 3] = ["Leer las notas", "Comparar las propuestas", "Escribir el resumen"];

    fn list(steps: &[&str]) -> Option<Vec<String>> { Some(steps.iter().map(ToString::to_string).collect()) }

    fn told(steps: &[&str], done: usize) -> Result<Told, &'static str> { Ok(Told { steps: list(steps).unwrap(), done }) }

    #[test]
    fn a_count_alone_is_of_the_list_of_its_own_request() {
        let mut listed = Listed::default();
        assert!(listed.tell("uno", None, Some(1)).is_err(), "there is nothing to count");
        assert_eq!(listed.tell("uno", list(&THREE), None), told(&THREE, 0));
        assert_eq!(listed.tell("uno", None, Some(2)), told(&THREE, 2));
        assert_eq!(listed.tell("uno", None, Some(9)), told(&THREE, 3), "no more than there are");
        assert!(listed.tell("dos", None, Some(1)).is_err());
        assert!(listed.tell("uno", None, None).is_err());
    }

    #[test]
    fn a_list_again_without_a_count_keeps_what_was_done() {
        let mut listed = Listed::default();
        listed.tell("uno", list(&THREE), None).unwrap();
        assert_eq!(listed.tell("uno", list(&THREE[1..]), None), told(&THREE, 1), "what it leaves out of the front is done");
        assert_eq!(listed.tell("uno", list(&THREE), None), told(&THREE, 1), "the same list takes nothing back");
        let other = ["Leer las notas", "Escribir el informe"];
        assert_eq!(listed.tell("uno", list(&other[1..]), None), told(&other, 1), "and what is left may change");
        assert_eq!(listed.tell("dos", list(&THREE[1..]), None), told(&THREE[1..], 0), "another request starts without any");
    }

    /// The model counts what it wrote, and nobody does some of it.
    #[test]
    fn what_is_no_work_counts_for_nobody() {
        let mut listed = Listed::default();
        let written = ["Crear el proyecto tienda", "Esperar tu confirmación", "Escribir el README"];
        assert_eq!(listed.tell("uno", list(&written), Some(2)), told(&[written[0], written[2]], 1));
    }

    #[test]
    fn a_reminder_comes_once_for_a_missing_list_and_once_for_a_long_step() {
        let mut listed = Listed::default();
        let reminders = |listed: &mut Listed| (0..12).filter_map(|n| listed.worked("uno").map(|note| (n, note))).collect::<Vec<_>>();
        assert_eq!(reminders(&mut listed), [(UNLISTED - 1, LIST_THEM.to_owned())]);
        listed.tell("uno", list(&THREE), Some(1)).unwrap();
        let notes = reminders(&mut listed);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].0 == LONG - 1 && notes[0].1.contains("«Comparar las propuestas»") && notes[0].1.contains("«done»: 2"), "{notes:?}");
        listed.tell("uno", None, Some(3)).unwrap();
        assert!(reminders(&mut listed).is_empty(), "nothing is left to count");
    }

    #[test]
    fn the_answer_is_the_end_of_the_last_step_and_of_no_other() {
        let mut listed = Listed::default();
        listed.tell("uno", list(&THREE), None).unwrap();
        assert!(!listed.ends_with_the_answer("uno"));
        listed.tell("uno", None, Some(1)).unwrap();
        listed.worked("uno");
        assert!(!listed.ends_with_the_answer("uno"), "two are left");
        listed.tell("uno", None, Some(2)).unwrap();
        listed.worked("uno");
        assert!(listed.ends_with_the_answer("uno") && !listed.ends_with_the_answer("dos"));
    }
}
