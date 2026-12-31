//! A compact, always-visible branch under each command or remote launch.
//! The parent is the tool, the child is observed state, not model prose.
use super::{base, cells, margin, spent, theme, tool_cell_clip, tool_ui_text, Entry, Line, Log, Modifier, Span, CODE, MUTED};
use crate::aether::activity::{Outcome, Phase, Update};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) struct Row {
    job: Update,
    seconds: u64,
}

impl Log {
    pub(super) fn receipt(&mut self, update: Update) {
        let row = Row::new(update);
        if let Some(Entry::Receipt(slot)) = self.entries.iter_mut().rev()
            .find(|entry| matches!(entry, Entry::Receipt(old) if old.id() == row.id()))
        {
            *slot = row;
            self.bump_revision();
        } else {
            // A terminal update is self-contained if pressure displaced its start.
            self.push_background(Entry::Receipt(row));
        }
    }
}

impl Row {
    fn new(mut job: Update) -> Self {
        job.label = tool_ui_text(&job.label, 144);
        job.detail = tool_ui_text(&job.detail, 128);
        for action in &mut job.actions { *action = tool_ui_text(action, 96); }
        let seconds = job.duration.unwrap_or_else(|| job.since.elapsed()).as_secs();
        Self { job, seconds }
    }

    pub(super) fn id(&self) -> u64 { self.job.id }

    pub(super) fn tick(&mut self) -> bool {
        if self.job.duration.is_some() { return false; }
        let seconds = self.job.since.elapsed().as_secs();
        std::mem::replace(&mut self.seconds, seconds) != seconds
    }

    pub(super) fn lines(&self, width: usize) -> Vec<Line<'static>> {
        let job = &self.job;
        let (mark, state, ink) = match job.phase {
            Phase::Preparing => ("○", "Preparando", theme::NEUTRAL),
            Phase::Waiting => ("◷", "En espera", theme::NEUTRAL),
            Phase::Running => ("●", "En ejecución", theme::CYAN),
            Phase::Ended(Outcome::Succeeded) => ("✓", "Completado", theme::EMERALD),
            Phase::Ended(Outcome::Failed) => ("✕", "Falló", theme::RUBY),
            Phase::Ended(Outcome::Cancelled) => ("■", "Cancelado", theme::AMBER),
            Phase::Ended(Outcome::Unknown) => ("?", "Sin confirmar", theme::AMBER),
        };
        let muted = base().fg(MUTED);
        let rail = base().fg(theme::FAINT);
        let clock = job.duration.map_or_else(|| clock(self.seconds), |t| spent(t.as_millis()));
        let mut head = vec![margin(), Span::styled(mark, base().fg(ink))];
        if width < 4 { return vec![Line::from(head)]; }
        head.push(Span::styled(" ", base()));
        let room = width.min(99) - 2;
        let clock_width = cells(&clock);
        let timed = room >= clock_width + 14;
        let available = if timed { room - clock_width - 2 } else { room };
        // Keep the action at the reading edge and align the tool and clock
        // across siblings. On small screens the action gets its own line.
        let badge = cells(job.tool) + 2;
        let inline = !job.label.is_empty() && cells(&job.label) + 3 + badge <= available;
        let title = if inline { job.label.as_str() } else { job.tool };
        let title = tool_cell_clip(title, available);
        let spare = available.saturating_sub(cells(&title));
        head.push(Span::styled(title, base().fg(theme::TEXT).add_modifier(Modifier::BOLD)));
        if inline {
            head.push(Span::styled(" ".repeat(spare - badge), base()));
            head.push(Span::styled(format!(" {} ", job.tool), base().fg(theme::NEUTRAL).bg(theme::PILL_BG)));
        } else if timed {
            head.push(Span::styled(" ".repeat(spare), base()));
        }
        if timed { head.push(Span::styled(format!("  {clock}"), muted)); }
        let mut lines = vec![Line::from(head)];
        let child = width - 3;
        let branch = |guide: &'static str, text: &str, style| Line::from(vec![
            margin(), Span::styled(guide, rail), Span::styled(tool_cell_clip(text, child), style),
        ]);
        if !inline && !job.label.is_empty() { lines.push(branch("│  ", &job.label, base().fg(CODE))); }
        for action in &job.actions {
            lines.push(branch("├─ ", action, base().fg(CODE)));
        }
        let state = tool_cell_clip(state, child);
        let spare = child - cells(&state);
        let below = !job.detail.is_empty() && cells(&job.detail) + 3 > spare;
        let mut status = vec![margin(), Span::styled(if below { "├─ " } else { "╰─ " }, rail), Span::styled(state, base().fg(ink))];
        if !below && !job.detail.is_empty() {
            status.push(Span::styled(" · ", rail));
            status.push(Span::styled(job.detail.clone(), muted));
        }
        lines.push(Line::from(status));
        if below { lines.push(branch("╰─ ", &job.detail, muted)); }
        lines
    }
}

pub(super) fn clock(seconds: u64) -> String {
    let minutes = seconds / 60;
    if minutes < 60 { format!("{minutes:02}:{:02}", seconds % 60) }
    else { format!("{}:{:02}:{:02}", minutes / 60, minutes % 60, seconds % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use crate::aether::AetherEvent;

    #[test]
    fn parallel_jobs_update_in_place_without_consuming_a_streamed_answer() {
        let mut log = Log::default();
        log.apply(&AetherEvent::SayDelta { text: "Una ".into() });
        let job = |id| Update {
            id, tool: "cloud_machine", label: "Codex · 東京".into(), detail: format!("VM · run-{id}"),
            phase: Phase::Running, since: Instant::now(), duration: None, actions: vec!["$ cargo test".into()],
        };
        log.receipt(job(1));
        log.receipt(job(2));
        log.receipt(Update { phase: Phase::Ended(Outcome::Failed), duration: Some(Duration::from_millis(325)), ..job(1) });
        log.apply(&AetherEvent::SayDelta { text: "respuesta".into() });
        assert_eq!(log.entries().count(), 3);
        assert!(matches!(log.entries().last(), Some(Entry::Aether { text, .. }) if text.contains("Una respuesta")));
        let rows = super::super::window(&log, 80, 20, 0);
        let words = rows.iter().map(Line::to_string).collect::<Vec<_>>().join("\n");
        for part in ["cloud_machine", "Codex · 東京", "├─ $ cargo test", "run-1", "Falló", "325 ms", "run-2", "En ejecución"] {
            assert!(words.contains(part), "{words}");
        }
        for width in 8..=80 {
            let lines = Row::new(job(1)).lines(width);
            assert!(lines.iter().all(|line| line.width() <= width + 1), "{width}: {lines:?}");
        }
        let row = Row::new(job(2));
        let wide = row.lines(80);
        let header = wide[0].to_string();
        assert!(header.starts_with(" ● Codex · 東京") && header.contains("cloud_machine"), "{header}");
        assert_eq!(wide[0].width(), 81); // inner width plus the left margin
        let compact = row.lines(26);
        assert!(compact[0].to_string().contains("cloud_machine"));
        assert_eq!(compact[1].to_string(), " │  Codex · 東京");
        assert!(compact.last().unwrap().to_string().contains("run-2"));
    }
}
