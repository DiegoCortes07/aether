//! The boundary belongs to the displayed history, not the stored conversation.
use super::*;
use crate::aether::history_window::{turn_key, Window};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) struct Divider {
    cut: bool,
    facts: Vec<String>,
}

fn key(entry: &Entry) -> Option<u64> {
    match entry {
        Entry::User(sent) => Some(turn_key(true, sent.text.strip_prefix(panel::VOICE_MARK).unwrap_or(&sent.text))),
        Entry::Aether { text, is_final: true } => Some(turn_key(false, text)),
        _ => None,
    }
}

impl Log {
    /// On resume only the hard maximum is known. The next actual prompt
    /// replaces it, including any extra turns dropped to fit that engine.
    pub(super) fn resume_window(&mut self) {
        let n = crate::aether::HISTORY_TURNS;
        if self.entries.len() > n {
            self.entries.insert(self.entries.len() - n, Entry::Context(Divider { cut: true, facts: Vec::new() }));
            self.trim();
        }
    }

    pub(super) fn show_window(&mut self, window: Window) -> bool {
        let previous = self.entries.iter().position(|e| matches!(e, Entry::Context(_)));
        let old = previous.and_then(|i| self.entries.remove(i));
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
        if !cut && facts.is_empty() { return old.is_some(); }
        let entry = Entry::Context(Divider { cut, facts });
        let changed = previous != Some(first) || old.as_ref() != Some(&entry);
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
        let facts = if self.facts.is_empty() { "sin datos".to_owned() } else { self.facts.join(" · ") };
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
        rows(log, 80, 100).iter().map(|line| line.spans.iter()
            .map(|span| span.content.as_ref()).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn resumed_history_marks_only_the_turns_outside_the_maximum_window() {
        let n = crate::aether::HISTORY_TURNS;
        let mut log = Log::from_history(&turns(n));
        assert!(!screen(&log).contains("Fuera de contexto"));
        log.show_history(&turns(n + 1));
        let text = screen(&log);
        let at = text.find("Fuera de contexto").expect("history divider");
        assert!(text[..at].contains("turno-00") && text[at..].contains("turno-01"), "{text}");
        assert!(text.contains("Hechos fijados · sin datos"));
        log.clear();
        assert!(screen(&log).is_empty());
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
