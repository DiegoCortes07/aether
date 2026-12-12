use super::theme;
use super::super::{cells, tool_cell_clip, tool_ui_text};
use crate::aether::AetherEvent;
use crate::tui::universe::NIGHT;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
enum Status {
    #[default]
    Pending,
    Attended,
    Running,
    Waiting,
    Done,
    Failed,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Pending => "pendiente",
            Self::Attended => "atendido",
            Self::Running => "en curso",
            Self::Waiting => "esperando",
            Self::Done => "hecho",
            Self::Failed => "falló",
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Self::Pending => "·",
            Self::Attended => "›",
            Self::Running => "✦",
            Self::Waiting => "◌",
            Self::Done => "✓",
            Self::Failed => "×",
        }
    }

    fn color(self) -> ratatui::style::Color {
        match self {
            Self::Pending => theme::MUTED,
            Self::Attended => theme::CYAN,
            Self::Running => theme::LAVENDER,
            Self::Waiting => theme::AMBER,
            Self::Done => theme::EMERALD,
            Self::Failed => theme::RUBY,
        }
    }
}

#[derive(Clone, Debug, Default, Hash, PartialEq, Eq)]
struct Step {
    label: String,
    status: Status,
}

/// The in-place transcript plan. Task snapshots describe only remaining work; disappearance never proves completion.
#[derive(Clone, Debug, Default, Hash, PartialEq, Eq)]
pub(in crate::tui::chat) struct Plan {
    steps: Vec<Step>,
    /// Event payloads have no call ID, so pair a start with the next result for that tool.
    active: Vec<(String, usize)>,
}

impl Plan {
    /// Merge remaining-step snapshots without dropping history or interpreting omission as success.
    pub(in crate::tui::chat) fn update(&mut self, event: &AetherEvent) {
        match event {
            AetherEvent::Tasks { tasks } => {
                for label in tasks {
                    if !label.trim().is_empty() {
                        let wanted = tasks.iter().filter(|candidate| *candidate == label).count();
                        let present = self.steps.iter().filter(|step| step.label == *label).count();
                        if present < wanted { self.steps.push(Step { label: label.clone(), status: Status::Pending }); }
                    }
                }
            }
            AetherEvent::ToolStart { tool, summary } => {
                if let Some(index) = self.correlated_index(tool, summary) {
                    if self.steps[index].status == Status::Pending { self.steps[index].status = Status::Running; }
                    self.active.push((tool.clone(), index));
                }
            }
            AetherEvent::ToolWaiting { tool, summary } => {
                let active = self.active.iter().rposition(|(name, _)| name == tool);
                let index = active.map(|position| self.active.remove(position).1)
                    .or_else(|| self.correlated_index(tool, summary));
                if let Some(index) = index {
                    if !matches!(self.steps[index].status, Status::Done | Status::Failed) { self.steps[index].status = Status::Waiting; }
                }
            }
            AetherEvent::Tool { tool, ok, .. } => {
                if let Some(position) = self.active.iter().position(|(name, _)| name == tool) {
                    let (_, index) = self.active.remove(position);
                    if matches!(self.steps[index].status, Status::Running | Status::Waiting) {
                        self.steps[index].status = if *ok { Status::Done } else { Status::Failed };
                    }
                }
            }
            _ => {}
        }
    }

    /// Record engine consumption of a natural-language step, not successful execution or verification.
    pub(in crate::tui::chat) fn attended(&mut self, label: &str) {
        if let Some(step) = self.unique_step_mut(label) {
            if !matches!(step.status, Status::Failed | Status::Done) { step.status = Status::Attended; }
        }
    }

    pub(in crate::tui::chat) fn unstarted(&self) -> bool {
        self.steps.iter().all(|step| step.status == Status::Pending)
    }

    /// Render every known step in order, clipped by terminal cells and sanitized as a single line.
    pub(in crate::tui::chat) fn lines(&self, width: usize) -> Vec<Line<'static>> {
        if self.steps.is_empty() || width == 0 { return Vec::new(); }
        let heading = tool_cell_clip(&format!("✦ Plan · {}", self.steps.len()), width);
        let mut lines = vec![Line::styled(heading, Style::new().fg(theme::LAVENDER).bg(NIGHT).add_modifier(Modifier::BOLD))];
        for step in &self.steps {
            let state = tool_cell_clip(&format!("{} {} · ", step.status.glyph(), step.status.label()), width);
            let room = width.saturating_sub(cells(&state));
            let label = tool_cell_clip(&tool_ui_text(&step.label, 240), room);
            lines.push(Line::from(vec![
                Span::styled(state, Style::new().fg(step.status.color()).bg(NIGHT)),
                Span::styled(label, Style::new().fg(if step.status == Status::Pending { theme::MUTED } else { theme::TEXT }).bg(NIGHT)),
            ]));
        }
        lines
    }

    fn correlated_index(&self, tool: &str, summary: &str) -> Option<usize> {
        let label = format!("{tool}: {summary}");
        let exact = if self.count(summary) == 1 { Some(summary) }
            else if self.count(&label) == 1 { Some(label.as_str()) }
            else if summary.is_empty() && self.count(tool) == 1 { Some(tool) }
            else { None };
        exact.and_then(|label| self.steps.iter().position(|step| step.label == label))
    }

    fn count(&self, label: &str) -> usize { self.steps.iter().filter(|step| step.label == label).count() }

    fn unique_step_mut(&mut self, label: &str) -> Option<&mut Step> {
        if self.count(label) != 1 { return None; }
        self.steps.iter_mut().find(|step| step.label == label)
    }
}


#[cfg(test)]
mod tests;
