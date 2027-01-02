use super::theme;
use super::super::{cells, tool_cell_clip, tool_ui_text};
use crate::aether::AetherEvent;
use crate::tui::universe::NIGHT;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub(in crate::tui::chat) enum Status {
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
            Self::Pending => "○",
            Self::Attended => "›",
            Self::Running => "◉",
            Self::Waiting => "◌",
            Self::Done => "✓",
            Self::Failed => "×",
        }
    }

    fn color(self) -> ratatui::style::Color {
        match self {
            Self::Pending => theme::MUTED,
            Self::Attended => theme::CYAN,
            Self::Running => theme::CYAN,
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

/// Fewer steps than these are no plan: the live rows say what AETHER is at, and the pending list what comes after an answer.
pub(in crate::tui::chat) const MIN_STEPS: usize = 3;

/// The in-place transcript plan. Task snapshots describe only remaining work; disappearance never proves completion.
#[derive(Clone, Debug, Default, Hash, PartialEq, Eq)]
pub(in crate::tui) struct Plan {
    steps: Vec<Step>,
    /// Event payloads have no call ID, so pair a start with the next result for that tool.
    active: Vec<(String, usize)>,
    /// The model listed them all and counts them itself (`declare`): what is left of the request says nothing of them.
    declared: bool,
}

/// Only translate a known tool prefix. Keep the user's own task labels intact
/// and keep the original strings in the receipt for exact event correlation.
pub(in crate::tui::chat) fn display_task(label: &str) -> String {
    let (tool, hint) = label.split_once(": ").unwrap_or((label, ""));
    // A step that was refused carries the reason, in the engine's words: that is for the model.
    let refused = label.split_once(" (").map(|(tool, _)| tool).filter(|tool| !tool.is_empty() && tool.bytes().all(|c| c.is_ascii_lowercase() || c == b'_') && tool.contains('_'));
    let (tool, hint) = refused.map_or((tool, hint), |tool| (tool, ""));
    let action = match tool {
        "edit_file" if hint.is_empty() => return "Otro cambio".into(),
        "read_file" => "Leer",
        "list_dir" => "Revisar la carpeta",
        "search" => "Buscar",
        "edit_file" => "Editar",
        "git_status" | "repo_status" => "Revisar cambios en",
        "worktrees_status" => "Revisar las ramas de",
        "worktrees_integrate_plan" => "Preparar la integración en",
        "worktrees_integrate_apply" => "Integrar las ramas de",
        "integrate_agent_projects" => return "Verificar e integrar en main el trabajo de los agentes".into(),
        "agent_integration_status" => return "Comprobar el resultado de la integración".into(),
        "run_command" => return "Ejecutar el comando solicitado".into(),
        // The hint is where it works: the name of the folder says it, its whole path is on the card.
        "dispatch_mission" | "start_agent" => {
            let place = hint.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or_default();
            return if place.is_empty() { "Nuevo agente".into() } else { format!("Nuevo agente en {place}") };
        }
        "verification_status" => "Revisar las pruebas de",
        _ => return super::super::topic(tool).map_or_else(|| label.to_owned(), |topic| format!("Revisar {topic}")),
    };
    if hint.is_empty() {
        action.trim_end_matches(" de").trim_end_matches(" en").to_owned()
    } else {
        format!("{action} {hint}")
    }
}

impl Plan {
    pub(in crate::tui::chat) fn steps_len(&self) -> usize { self.steps.len() }
    /// The steps that are behind, however they ended, of all of them.
    pub(in crate::tui::chat) fn gone(&self) -> (usize, usize) {
        (self.steps.iter().filter(|step| matches!(step.status, Status::Done | Status::Attended | Status::Failed)).count(), self.steps.len())
    }

    /// Whether there is a plan to show, and not just a step or two.
    pub(in crate::tui::chat) fn shown(&self) -> bool { self.steps.len() >= MIN_STEPS }

    pub(in crate::tui::chat) fn is_declared(&self) -> bool { self.declared }

    /// All the steps of the request, the first `done` of them behind, as the one who does them says: the next one is the
    /// one in course.
    pub(in crate::tui::chat) fn declare(&mut self, steps: &[String], done: usize) {
        let status = |at: usize| match at.cmp(&done) { Ordering::Less => Status::Done, Ordering::Equal => Status::Running, Ordering::Greater => Status::Pending };
        self.steps = steps.iter().enumerate().map(|(at, label)| Step { label: label.clone(), status: status(at) }).collect();
        self.active.clear();
        self.declared = true;
    }

    /// The turn ended well: with only the one in course left, its answer was the end of it. With more, nobody knows.
    pub(in crate::tui::chat) fn answered(&mut self) {
        if !self.declared || self.steps.iter().any(|step| step.status == Status::Pending) { return; }
        for step in self.steps.iter_mut().filter(|step| step.status == Status::Running) { step.status = Status::Done; }
    }

    /// Each step, in the user's words, and how it stands.
    pub(in crate::tui::chat) fn told(&self) -> impl Iterator<Item = (String, Status)> + '_ {
        self.steps.iter().map(|step| (display_task(&tool_ui_text(&step.label, 240)), step.status))
    }

    /// Merge remaining-step snapshots without dropping history or interpreting omission as success.
    pub(in crate::tui::chat) fn update(&mut self, event: &AetherEvent) {
        if self.declared { return; }
        match event {
            AetherEvent::Tasks { tasks } => {
                self.recount(tasks);
                for label in tasks {
                    if !label.trim().is_empty() {
                        let wanted = tasks.iter().filter(|candidate| *candidate == label).count();
                        let present = self.steps.iter().filter(|step| step.label == *label).count();
                        if present < wanted { self.steps.push(Step { label: label.clone(), status: Status::Pending }); }
                    }
                }
                self.drop_withdrawn(tasks);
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

    /// A step for several agents says how many it already had («… (van 1 de 3)»). With another count it is the same step, and
    /// it stays where it was.
    fn recount(&mut self, tasks: &[String]) {
        const COUNT: &str = " (van ";
        // A longer count leaves less room for the words before it.
        let said = |label: &str| label.split(COUNT).next().unwrap_or_default().trim_end_matches(['…', ' ']).to_owned();
        for label in tasks {
            if !label.contains(COUNT) || self.count(label) > 0 { continue; }
            let own = said(label);
            let same = |old: &str| { let old = said(old); own.starts_with(&old) || old.starts_with(&own) };
            if let Some(step) = self.steps.iter_mut().find(|step| step.status == Status::Pending && !tasks.contains(&step.label) && same(&step.label)) {
                step.label.clone_from(label);
            }
        }
    }

    /// Forget the steps that never began and that the engine no longer lists: each one became the question on screen, went
    /// with an agent or was withdrawn. None is pending any more, and nothing says that it was done.
    fn drop_withdrawn(&mut self, tasks: &[String]) {
        let mut index = 0;
        while index < self.steps.len() {
            let step = &self.steps[index];
            let listed = tasks.iter().filter(|label| **label == step.label).count();
            let pending = self.steps.iter().filter(|other| other.status == Status::Pending && other.label == step.label).count();
            if step.status != Status::Pending || pending <= listed { index += 1; continue; }
            self.steps.remove(index);
            for (_, at) in self.active.iter_mut().filter(|(_, at)| *at > index) { *at -= 1; }
        }
    }

    /// Record engine consumption of a natural-language step, not successful execution or verification.
    pub(in crate::tui::chat) fn attended(&mut self, label: &str) {
        if self.declared { return; }
        if let Some(step) = self.unique_step_mut(label) {
            if !matches!(step.status, Status::Failed | Status::Done) { step.status = Status::Attended; }
        }
    }

    pub(in crate::tui::chat) fn unstarted(&self) -> bool {
        self.steps.iter().all(|step| step.status == Status::Pending)
    }

    /// Render every known step in order, clipped by terminal cells and sanitized as a single line.
    pub(in crate::tui::chat) fn lines(&self, width: usize) -> Vec<Line<'static>> {
        if !self.shown() || width == 0 { return Vec::new(); }
        let heading = tool_cell_clip(&format!("✦ Plan · {}", self.steps.len()), width);
        let mut lines = vec![Line::styled(heading, Style::new().fg(theme::LAVENDER).bg(NIGHT).add_modifier(Modifier::BOLD))];
        for step in &self.steps {
            let state = tool_cell_clip(&format!("{} {} · ", step.status.glyph(), step.status.label()), width);
            let room = width.saturating_sub(cells(&state));
            let label = tool_cell_clip(&display_task(&tool_ui_text(&step.label, 240)), room);
            let modifier = if step.status == Status::Done { Modifier::CROSSED_OUT } else { Modifier::empty() };
            lines.push(Line::from(vec![
                Span::styled(state, Style::new().fg(step.status.color()).bg(NIGHT)),
                Span::styled(label, Style::new().fg(if step.status == Status::Pending { theme::MUTED } else { theme::TEXT }).bg(NIGHT).add_modifier(modifier)),
            ]));
        }
        lines
    }

    /// The steps alone, as the designs list them: a mark and its words, with the word of the state only where the mark
    /// does not say it. The one in course is the one that stands out.
    pub(in crate::tui::chat) fn bare_lines(&self, width: usize) -> Vec<Line<'static>> {
        if !self.shown() || width == 0 { return Vec::new(); }
        let ink = |color| Style::new().fg(color).bg(NIGHT);
        self.steps.iter().map(|step| {
            let words = match step.status {
                Status::Running => ink(theme::TEXT).add_modifier(Modifier::BOLD),
                Status::Done | Status::Attended => ink(theme::MUTED),
                Status::Pending => ink(theme::NEUTRAL),
                Status::Waiting | Status::Failed => ink(theme::TEXT),
            };
            let said = match step.status {
                Status::Waiting | Status::Failed => format!("  {}", step.status.label()),
                _ => String::new(),
            };
            let label = tool_cell_clip(&display_task(&tool_ui_text(&step.label, 240)), width.saturating_sub(2 + cells(&said)));
            Line::from(vec![
                Span::styled(format!("{} ", step.status.glyph()), ink(step.status.color())),
                Span::styled(label, words),
                Span::styled(said, ink(step.status.color())),
            ])
        }).collect()
    }

    /// The latest snapshot selects remaining steps, but only a tool result can
    /// mark one complete. A consumed or missing task must not steal the focus.
    pub(in crate::tui::chat) fn progress_lines(&self, width: usize, rows: usize, remaining: &[String]) -> Vec<Line<'static>> {
        use super::progress::{self, Item, Role};
        let items: Vec<_> = self.steps.iter().map(|step| {
            let role = match step.status {
                Status::Running => Role::Active,
                Status::Waiting => Role::Waiting,
                Status::Done => Role::Complete,
                Status::Pending if remaining.contains(&step.label) => Role::Pending,
                _ => Role::Other,
            };
            Item { label: display_task(&step.label), glyph: step.status.glyph(), color: step.status.color(), role }
        }).collect();
        let title = if self.unstarted() { format!("Pendientes · {}", items.len()) }
            else { progress::heading("Tareas", &items) };
        progress::lines(&title, &items, width, rows)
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

#[cfg(test)]
mod label_tests {
    use super::display_task;

    #[test]
    fn a_launch_is_named_by_its_folder_and_never_by_its_whole_path() {
        for (label, said) in [("start_agent: C:\\Trabajo\\tienda", "Nuevo agente en tienda"), ("dispatch_mission: /home/ana/tienda/", "Nuevo agente en tienda"), ("start_agent", "Nuevo agente"), ("Arreglar el cupón", "Arreglar el cupón"),
            ("edit_file (budget (supera el límite de 1 archivo))", "Otro cambio"), ("Revisar tienda (rápido)", "Revisar tienda (rápido)")] {
            assert_eq!(display_task(label), said);
        }
    }
}
