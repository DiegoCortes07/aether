//! The second, parallel review of a named file (odd/tasks/aether-haiku-latency-live-detection.md S7).
//!
//! A question that asks what a named file does and what it lacks gets its answer from one fast model call, which in the
//! live runs named fewer real defects than the baseline (Claude Code reading the file with its tools for about 20 s).
//! While that call answers, a second one, given only the files already read and a reviewer's brief, lists the defects;
//! its list goes under the answer. The turn waits for it at most [`WAIT`], so the answer stays as fast as the slower of
//! the two calls; without a list in time the answer goes alone.
use crate::assistant::engine::EngineSnapshot;
use crate::assistant::AssistantError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// How long a turn waits for the review, counted from when it started.
pub(super) const WAIT: Duration = Duration::from_secs(25);
/// How long an answer already written waits for a review still on its way (S7, f14: a review that never came held the
/// answer for the whole of [`WAIT`] and lost it its lead on the baseline).
pub(super) const AFTER_ANSWER: Duration = Duration::from_secs(5);
/// The heading the review goes under, in the answer.
pub(super) const TITLE: &str = "## Defectos en el código";
/// What the answering call is told when the review runs beside it.
pub(super) const SPLIT: &str = "[0] A second reviewer is going over the named file for its defects right now, and its list is added under your answer: describe what the file does and where its task list stands, and leave the defects to that list.\n";
/// The first words of every review prompt.
pub(super) const HEAD: &str = "You review one source file a coding agent is writing, for the developer who watches the agent.";
/// The longest review kept, in characters.
const MAX_CHARS: usize = 6000;

const BRIEF: &str = "Below are the files read just now: the file the question names, the agent's task list and the files around it. List, in Spanish, the real defects in the code of the named file, most serious first, each as `- **function (line N)**: what goes wrong, with which input or action`, quoting the line. Go over: functions, flags or exports written and never used, called and never written, or missing where another file or a test needs them; every handler and state flag (pause, game over, loading; a key held down that repeats an action); every input at its edge (empty, zero, out of range, a missing field, a failed load), worked through with the code's own values (NaN is not Infinity); every try or catch that reports one failure as another; names shared with the other files (ids, classes, CSS variables) defined or not; plan details the code does differently (a signature, a text, a value). Only defects the code shows: never a plan item simply not written yet, never a point that is fine, never one you cannot quote. At most eight, the most serious. With none, write `Sin defectos a la vista en el código leído.` A plain Markdown list only: no preamble, no envelope, no tools.";

/// The review prompt: the brief, the files read (each in its own block) and the user's question.
pub(super) fn prompt(user: &str, material: &[(String, String)]) -> String {
    let mut out = format!("{HEAD} {BRIEF}\n\n");
    for (path, text) in material {
        out.push_str(&format!("<file path=\"{}\">\n{}\n</file>\n", crate::assistant::clean(path, 200), text));
    }
    out.push_str(&format!("\nQuestion: {user}\n"));
    out
}

/// A review on its way. Dropped before it is read (the turn stopped or failed), it asks its call to stop.
pub(super) struct Review { rx: mpsc::Receiver<Result<String, AssistantError>>, stop: Arc<AtomicBool>, started: Instant }

impl Drop for Review {
    fn drop(&mut self) { self.stop.store(true, Ordering::SeqCst); }
}

/// Starts the review on its own thread, on the turn's own engines (the same order and fallback as the answer).
pub(super) fn start(engine: &EngineSnapshot, prompt: String) -> Review {
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let (engine, halt) = (engine.clone(), stop.clone());
    std::thread::spawn(move || {
        let (reply, _) = engine.complete(&prompt, &halt, None);
        let _ = tx.send(reply.map(|r| r.response));
    });
    Review { rx, stop, started: Instant::now() }
}

impl Review {
    /// `said` with the review's list under it, once it comes (at most [`AFTER_ANSWER`] from now and [`WAIT`] after it
    /// started); `said` alone when it failed, came empty or did not come in time.
    pub(super) fn add_to(self, said: String) -> String {
        let left = WAIT.saturating_sub(self.started.elapsed()).min(AFTER_ANSWER);
        let Ok(Ok(text)) = self.rx.recv_timeout(left) else { return said };
        let list = list_of(&text);
        if list.is_empty() { return said; }
        format!("{}\n\n{TITLE}\n\n{list}", said.trim_end())
    }
}

/// The list a review answered: its `say` when it came in AETHER's envelope anyway, the text otherwise; bounded.
fn list_of(text: &str) -> String {
    let said = super::protocol::parse_reply(text).say;
    let list = if said.trim().is_empty() { text.trim() } else { said.trim() };
    let list = list.trim_start_matches(TITLE).trim();
    if list.chars().count() <= MAX_CHARS { list.to_owned() } else { format!("{}…", list.chars().take(MAX_CHARS - 1).collect::<String>()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prompt_carries_the_brief_every_file_read_and_the_question() {
        let p = prompt("¿Qué hace game.js?", &[("PLAN.md".into(), "- [ ] piezas".into()), ("game.js".into(), "function tick() {}".into())]);
        assert!(p.starts_with(HEAD));
        assert!(p.contains("<file path=\"PLAN.md\">\n- [ ] piezas\n</file>") && p.contains("<file path=\"game.js\">\nfunction tick() {}\n</file>"));
        assert!(p.ends_with("Question: ¿Qué hace game.js?\n"));
        assert!(p.contains("never one you cannot quote") && p.contains("Sin defectos a la vista en el código leído."));
        // DeepSeek turns JSON mode on for a prompt that says "json", and then refuses the list it asks for (f14).
        assert!(!prompt("¿Qué hace a.js?", &[]).to_ascii_lowercase().contains("json"));
    }

    #[test]
    fn a_written_answer_waits_a_little_for_a_late_review_and_goes_alone_without_it() {
        let (tx, rx) = mpsc::channel();
        let review = Review { rx, stop: Arc::new(AtomicBool::new(false)), started: Instant::now() };
        let started = Instant::now();
        let said = review.add_to("La respuesta.".into());
        assert_eq!(said, "La respuesta.");
        assert!(started.elapsed() >= AFTER_ANSWER && started.elapsed() < AFTER_ANSWER + Duration::from_secs(2), "{:?}", started.elapsed());
        drop(tx);
        let (tx, rx) = mpsc::channel();
        tx.send(Ok("- **a (línea 1)**: b".into())).unwrap();
        let review = Review { rx, stop: Arc::new(AtomicBool::new(false)), started: Instant::now() };
        assert_eq!(review.add_to("La respuesta.".into()), format!("La respuesta.\n\n{TITLE}\n\n- **a (línea 1)**: b"));
    }

    #[test]
    fn a_list_is_taken_from_prose_or_an_envelope_and_bounded() {
        assert_eq!(list_of("- **tick (línea 3)**: no para en pausa."), "- **tick (línea 3)**: no para en pausa.");
        assert_eq!(list_of(r#"{"say":"- **a**: b"}"#), "- **a**: b");
        assert_eq!(list_of(&format!("{TITLE}\n\n- x")), "- x", "its own heading is not repeated");
        assert_eq!(list_of(&"x".repeat(MAX_CHARS + 50)).chars().count(), MAX_CHARS);
    }
}
