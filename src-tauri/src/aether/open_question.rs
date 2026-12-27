//! What AETHER still has open, or has just closed, about a question to the user (a launch above all).
//!
//! The conversation only keeps the words said. A card the screen shows, an Esc over the picker, a «dale» that is not a
//! plain yes, a «no»: none of them is a turn, so the next prompt would not know the proposal ever existed (its agent, its
//! model, its task) and would ask for what the user had already said. The `Ledger` keeps a few short notes, in memory and
//! for this run only, and `render` words them for the `<world>` block of every prompt.
use super::*;

/// Notes kept: the newest ones.
const KEEP: usize = 5;
/// Characters of one note: room for a whole launch task (800) and the words around it.
const NOTE_CHARS: usize = 1_100;
/// A note older than this is no longer «lo último que pasó».
const FRESH_MS: u64 = 30 * 60_000;

#[derive(Default)]
pub(super) struct Ledger(Mutex<Vec<(u64, String)>>);

impl Ledger {
    pub(super) fn note(&self, text: &str) { self.note_at(crate::collector::now_ms(), text); }

    fn note_at(&self, now: u64, text: &str) {
        let mut notes = self.0.lock().unwrap();
        notes.push((now, clean(text, NOTE_CHARS)));
        let extra = notes.len().saturating_sub(KEEP);
        notes.drain(..extra);
    }

    pub(super) fn clear(&self) { self.0.lock().unwrap().clear(); }

    /// The lines for the `<world>` block: the question open now (`open`) and the fresh notes, newest last. Empty when
    /// there is nothing to say, so a world without questions is the world it always was.
    pub(super) fn render(&self, now: u64, open: Option<&str>) -> String {
        let mut out = String::new();
        if let Some(open) = open {
            out.push_str(&format!("\nPregunta abierta ahora (espera «sí» o «no» del usuario; no la repitas ni pidas de nuevo sus datos): {}", clean(open, NOTE_CHARS)));
        }
        let notes = self.0.lock().unwrap();
        let fresh: Vec<&(u64, String)> = notes.iter().filter(|(ts, _)| now.saturating_sub(*ts) <= FRESH_MS).collect();
        if !fresh.is_empty() {
            out.push_str("\nPropuestas recientes que ya no esperan respuesta (la más nueva, al final). Si el usuario pide seguir con una («dale, inicia al agente»), vuelve a proponerla con el mismo agente, modelo, carpeta y tarea; no le pidas otra vez lo que ya dijo:");
            for (ts, text) in fresh {
                out.push_str(&format!("\n- hace {}: {text}", age(now.saturating_sub(*ts))));
            }
        }
        if !out.is_empty() { out.push('\n'); }
        out
    }
}

fn age(ms: u64) -> String {
    match ms / 1_000 {
        s if s < 90 => format!("{s} s"),
        s => format!("{} min", s / 60),
    }
}

impl Pending {
    /// What the question is about, in a line of words the model can act on again.
    pub(super) fn summary(&self) -> String {
        match self {
            Pending::Selection(s) => s.summary(),
            Pending::Batch(batch) => batch.summary.clone(),
            Pending::LaunchApproval(approval, _) => match &approval.card {
                AetherEvent::Confirm { what, .. } => what.clone(),
                _ => String::new(),
            },
            Pending::Action { proposal, .. } => clean(&proposal.title, 200),
            Pending::Op { op, .. } => op_summary(op),
        }
    }
}

impl Aether {
    /// The «lo último» of the questions, for the world the model reads: the live one and the notes of what closed.
    pub(super) fn open_question_text(&self, now: u64) -> String {
        let open = {
            let slot = self.pending.lock().unwrap();
            slot.as_ref().filter(|p| p.expires_at() >= now).map(Pending::summary).filter(|s| !s.is_empty())
        };
        self.ledger.render(now, open.as_deref())
    }

    /// Notes how a question closed, with what it was about; nothing when it said nothing.
    pub(super) fn note_closed(&self, how: &str, pending: &Pending) {
        let summary = pending.summary();
        if !summary.is_empty() { self.ledger.note(&format!("{how}: {summary}")); }
    }
}

/// Whether `text` only asks something, with or without its question mark: what was open may still be wanted.
pub(super) fn asks(text: &str) -> bool {
    let words = super::context::work_state::fold(text);
    text.contains(['?', '¿']) || words.trim_start().starts_with("por que ")
        || words.split_whitespace().next().is_some_and(|first| matches!(first, "como" | "cual" | "cuales" | "cuanto" | "cuantos" | "cuando" | "quien" | "donde"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_told_from_a_new_request_with_or_without_its_mark() {
        for text in ["como van", "cómo van?", "¿qué modelo usa", "por que en esa carpeta", "cuanto tarda"] { assert!(asks(text), "{text}"); }
        for text in ["mejor dime antes cómo va el repo", "déjalo", "usa codex", "por favor cambia la tarea"] { assert!(!asks(text), "{text}"); }
    }

    #[test]
    fn it_keeps_the_newest_notes_and_drops_the_stale_ones_and_says_nothing_when_empty() {
        let ledger = Ledger::default();
        assert_eq!(ledger.render(1_000, None), "");
        for i in 0..7 { ledger.note_at(1_000 + i, &format!("nota {i}")); }
        let text = ledger.render(2_000, None);
        assert!(!text.contains("nota 0") && !text.contains("nota 1") && text.contains("nota 2") && text.ends_with("nota 6\n"), "{text}");
        assert_eq!(ledger.render(1_000 + FRESH_MS + 100, None), "", "a note of half an hour ago is no longer the last thing");
        ledger.clear();
        assert_eq!(ledger.render(2_000, None), "");
    }

    #[test]
    fn a_note_is_one_cleaned_line_and_an_open_question_comes_first() {
        let ledger = Ledger::default();
        ledger.note_at(0, "tarea\ncon \"comillas\"\ty saltos");
        let text = ledger.render(30_000, Some("iniciar agy"));
        assert!(text.starts_with("\nPregunta abierta ahora") && text.contains("iniciar agy"), "{text}");
        assert!(text.contains("- hace 30 s: tarea con 'comillas' y saltos"), "{text}");
    }
}
