//! The boundary belongs to the displayed history, not the stored conversation.
use super::*;
use crate::aether::history_window::{turn_key, Window};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) struct Divider {
    pub(super) cut: bool,
    pub(super) facts: Vec<String>,
}

fn key(entry: &Entry) -> Option<u64> {
    match entry {
        Entry::User(sent) => Some(turn_key(true, sent.text.strip_prefix(panel::VOICE_MARK).unwrap_or(&sent.text))),
        Entry::Aether { text, is_final: true } => Some(turn_key(false, text)),
        _ => None,
    }
}

impl Log {
    /// On resume only the bounded source maximum is known. The next actual prompt
    /// replaces it, including any extra turns dropped to fit that engine.
    pub(super) fn resume_window(&mut self) {
        let n = crate::aether::MAX_HISTORY_TURNS;
        if self.entries.len() > n {
            let index = self.entries.len() - n;
            self.details.entry_shift(index, true);
            self.entries.insert(index, Entry::Context(Divider { cut: true, facts: Vec::new() }));
            self.trim();
        }
    }

    pub(super) fn show_window(&mut self, window: Window) -> bool {
        let previous = self.entries.iter().position(|e| matches!(e, Entry::Context(_)));
        let old = previous.and_then(|i| {
            self.details.entry_shift(i, false);
            self.entries.remove(i)
        });
        // The current question is sent separately. Walk back in order: a
        // repeated 'sí' must bind to its own exchange, not the first one.
        let Some(current) = self.entries.iter().rposition(|e| matches!(e, Entry::User(_))) else {
            return old.is_some();
        };
        let mut first = current;
        let mut remaining = window.turns.as_slice();
        for (i, entry) in self.entries.iter().take(current).enumerate().rev() {
            if remaining.is_empty() { break; }
            let Some(k) = key(entry) else { continue };
            if let Some(j) = remaining.iter().rposition(|&x| x == k) {
                remaining = &remaining[..j];
                first = i;
            }
        }
        let cut = (first < current || window.turns.is_empty())
            && self.entries.iter().take(first).any(|e| key(e).is_some());
        let facts: Vec<_> = window.facts.iter().take(6).map(|s| tool_ui_text(s, 160))
            .filter(|s| !s.trim().is_empty()).collect();
        // What is still remembered matters only once something was left out.
        if !cut { return old.is_some(); }
        let entry = Entry::Context(Divider { cut, facts });
        let changed = previous != Some(first) || old.as_ref() != Some(&entry);
        self.details.entry_shift(first, true);
        self.entries.insert(first, entry);
        self.trim();
        changed
    }
}

impl Divider {
    pub(super) fn lines(&self, inner: usize) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        if self.cut {
            let label = tool_cell_clip("↑ Fuera de contexto · turnos anteriores ", inner);
            let rule = "─".repeat(inner.saturating_sub(cells(&label)));
            lines.push(Line::from(vec![margin(), Span::styled(label, base().fg(MUTED)), Span::styled(rule, base().fg(theme::NEUTRAL))]));
        }
        if self.facts.is_empty() { return lines; }
        let facts = self.facts.join(" · ");
        for row in last::wrap(&format!("Hechos fijados · {facts}"), inner) {
            lines.push(Line::from(vec![margin(), Span::styled(row, base().fg(LAVENDER))]));
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;

    fn turns(count: usize) -> Vec<AetherTurn> {
        (0..count).map(|i| AetherTurn {
            id: i as _, ts: 0, role: if i % 2 == 0 { "user" } else { "aether" }.into(),
            text: format!("turno-{i:02}"),
        }).collect()
    }

    fn screen(log: &Log) -> String {
        // This helper inspects log content, not a 100-row terminal viewport; the new
        // speaker bubbles can legitimately push the history divider above that viewport.
        rows(log, 80, total_rows(log, 80)).iter().map(|line| line.spans.iter()
            .map(|span| span.content.as_ref()).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn resumed_history_marks_only_turns_outside_the_bounded_estimate() {
        let n = crate::aether::MAX_HISTORY_TURNS;
        let mut log = Log::from_history(&turns(n));
        assert!(!screen(&log).contains("Fuera de contexto"));
        log.show_history(&turns(n + 1));
        assert!(matches!(log.entries.get(1), Some(Entry::Context(_))), "one older turn is outside the estimate");
        let text = screen(&log);
        assert!(text.contains("Fuera de contexto") && !text.contains("Hechos fijados"), "nothing is said of facts nobody pinned");
        log.clear();
        assert!(screen(&log).is_empty());
    }

    #[test]
    fn moving_the_window_keeps_the_receipt_on_its_own_answer() {
        use crate::aether::history_window::{turn_key, Window};
        let mut log = Log::from_history(&turns(4));
        assert!(log.annotate_answer(3, Some("observed-model".into()), None, Some(23)));
        log.push(Entry::User("siguiente".into()));
        log.show_window(Window { turns: vec![turn_key(false, "turno-03")], facts: vec![] });
        assert_eq!(log.details.answer_meta[&4].elapsed_ms, Some(23));
        log.show_window(Window { turns: vec![], facts: vec![] });
        assert_eq!(log.details.answer_meta[&3].model.as_deref(), Some("observed-model"));
        for _ in 0..super::super::MAX_ENTRIES {
            log.push(Entry::Notice("otra".into()));
        }
        assert!(log.details.answer_meta.is_empty());
    }

    #[test]
    fn effective_window_moves_in_place_ignoring_tools_and_hidden_history() {
        use crate::aether::history_window::{Window, turn_key};
        let mut log = Log::from_history(&turns(4));
        log.push(Entry::Notice("un aviso local".into()));
        log.push(Entry::User("petición actual".into()));
        let before = log.pushed();
        let window = Window {
            turns: vec![turn_key(true, "turno-02"), turn_key(false, "[opciones]"), turn_key(false, "turno-03")],
            facts: vec!["repo: cielo".into(), "rama: prueba\n\x1b[31mroja".into(), "decisión: esperar".into()],
        };
        log.show_window(window);
        let text = screen(&log);
        let at = text.find("Fuera de contexto").unwrap();
        assert!(text[..at].contains("turno-01") && text[at..].contains("turno-02"), "{text}");
        assert!(text.contains("repo: cielo") && text.contains("rama: prueba") && text.contains("decisión: esperar"));
        assert!(!text.contains('\x1b'));
        assert!(rows(&log, 20, 100).iter().all(|l| l.width() <= 20));
        log.show_window(Window { turns: vec![], facts: vec![] });
        let text = screen(&log);
        assert_eq!(text.matches("Fuera de contexto").count(), 1);
        let at = text.find("Fuera de contexto").unwrap();
        assert!(text[..at].contains("turno-03") && text[at..].contains("petición actual"));
        assert_eq!(before, log.pushed());
        log.apply(&AetherEvent::Cleared);
        assert!(!screen(&log).contains("Fuera de contexto"));
    }
}
