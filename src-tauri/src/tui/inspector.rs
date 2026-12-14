//! Switchable, read-only Orbit inspector panels.
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap},
    Frame,
};

use super::{detail, radar, theme, tree::TreeLine};
use crate::tui::chat::{InspectorMemory, Panel};

/// The Orbit detail pane selected by the user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum View {
    #[default]
    General,
    Agent,
    Memory,
}

impl View {
    /// Cycle through the three inspector panes in display order.
    pub(super) fn next(self) -> Self {
        match self {
            Self::General => Self::Agent,
            Self::Agent => Self::Memory,
            Self::Memory => Self::General,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Agent => "Agente",
            Self::Memory => "Memoria",
        }
    }
}

/// Draw the requested panel from the already-observed radar selection and chat state.
/// This function performs no I/O; missing observations remain explicitly unknown.
pub(super) fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    view: View,
    selected: Option<&TreeLine>,
    session: Option<&detail::Model>,
    panel: &Panel,
    hosted: Option<&str>,
) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Min(0)])
        .split(area);
    let tabs = [View::General, View::Agent, View::Memory]
        .into_iter()
        .map(|tab| {
            let label = if tab == view {
                format!("[{}]", tab.title())
            } else {
                format!(" {} ", tab.title())
            };
            let color = if tab == view {
                theme::LAVENDER
            } else {
                theme::MUTED
            };
            Span::styled(
                label,
                Style::new().fg(color).add_modifier(if tab == view {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
            )
        })
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(Line::from(tabs)), chunks[0]);

    let lines = match view {
        View::General => general_lines(selected, session),
        View::Agent => agent_lines(selected, session, hosted.and_then(|id| panel.mission_for_host(id))),
        View::Memory => memory_lines(&panel.inspector_memory()),
    };
    let paragraph = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::TOP)
                .border_style(Style::new().fg(theme::MUTED)),
        )
        .wrap(Wrap { trim: true });
    frame.render_widget(paragraph, chunks[1]);
}

fn general_lines(
    selected: Option<&TreeLine>,
    session: Option<&detail::Model>,
) -> Vec<Line<'static>> {
    let mut lines = vec![heading("ÓRBITA · GENERAL")];
    match selected {
        Some(TreeLine::Header {
            name,
            sessions,
            active,
            ..
        }) => {
            lines.push(fact("Proyecto", name.clone()));
            lines.push(fact("Sesiones", sessions.to_string()));
            lines.push(fact("Activas", active.to_string()));
        }
        Some(TreeLine::Section { kind, sessions, .. }) => {
            lines.push(fact("Grupo", kind.label().to_owned()));
            lines.push(fact("Sesiones", sessions.to_string()));
        }
        Some(TreeLine::Session { row, .. }) => {
            lines.push(fact(
                "Proyecto",
                row.project
                    .as_deref()
                    .unwrap_or("sin observación")
                    .to_owned(),
            ));
            lines.push(fact("Estado", radar::state_word(row.state).to_owned()));
            lines.push(fact("Actividad", row.word.to_owned()));
            if let Some(model) = session {
                lines.push(fact("Antigüedad", model.age.clone()));
            }
        }
        None => lines.push(muted("Selecciona una sesión o proyecto.")),
    }
    lines.push(fact("Rama", "sin observación".to_owned()));
    lines.push(fact("Git", "sin observación".to_owned()));
    lines
}

fn agent_lines(selected: Option<&TreeLine>, session: Option<&detail::Model>, mission: Option<&crate::aether::mission_card::MissionCard>) -> Vec<Line<'static>> {
    let Some(TreeLine::Session { row, .. }) = selected else {
        return vec![
            heading("ÓRBITA · AGENTE"),
            muted("Selecciona una sesión para ver su detalle."),
        ];
    };
    let Some(model) = session else {
        return vec![
            heading("ÓRBITA · AGENTE"),
            muted("Sin observación de detalle para esta sesión."),
        ];
    };
    let mut lines = vec![
        heading("ÓRBITA · AGENTE"),
        fact("Agente", model.name.clone()),
    ];
    if let Some(prompt) = &model.prompt {
        if !prompt.placeholder {
            lines.push(fact("Misión", prompt.body.clone()));
        }
    }
    lines.push(fact(
        "Modelo",
        model
            .model
            .clone()
            .unwrap_or_else(|| "sin observación".to_owned()),
    ));
    lines.push(fact(
        "Esfuerzo",
        model
            .effort
            .clone()
            .unwrap_or_else(|| "sin observación".to_owned()),
    ));
    lines.push(fact("Estado", radar::state_word(model.state).to_owned()));
    lines.push(fact("Actividad", row.word.to_owned()));
    lines.push(fact("Antigüedad", model.age.clone()));
    lines.push(fact("Commits", mission.and_then(|m| m.commits).map_or_else(|| "sin observación".to_owned(), |n| n.to_string())));
    if let Some(branch) = mission.and_then(|m| m.branch.as_ref()) {
        lines.push(fact("Rama de misión", branch.clone()));
    }
    lines.push(fact("Subagentes", model.subs.len().to_string()));
    lines.extend(model.open.iter().map(|tool| {
        let detail = if tool.detail.is_empty() {
            tool.name.clone()
        } else {
            format!("{} · {}", tool.name, tool.detail)
        };
        fact("En curso", detail)
    }));
    lines.extend(model.files.iter().map(|file| {
        let delta = format_file_delta(Some((file.added, file.removed)));
        fact("Archivo", format!("{} · {delta}", file.name))
    }));
    lines.extend(model.facts.iter().map(|item| fact("Dato", item.clone())));
    for sub in &model.subs {
        let task = sub.task.as_deref().unwrap_or("sin tarea observada");
        lines.push(fact(
            "↳ Subagente",
            format!("{} · {:?} · {} · {task}", sub.role, sub.state, sub.age),
        ));
    }
    lines
}

fn format_file_delta(delta: Option<(Option<u32>, Option<u32>)>) -> String {
    let Some((added, removed)) = delta else {
        return "sin observación".to_owned();
    };
    match (added, removed) {
        (Some(added), Some(removed)) => format!("+{added} / −{removed}"),
        (Some(added), None) => format!("+{added}"),
        (None, Some(removed)) => format!("−{removed}"),
        (None, None) => "sin delta observado".to_owned(),
    }
}

fn memory_lines(memory: &InspectorMemory) -> Vec<Line<'static>> {
    let mut lines = vec![
        heading("ÓRBITA · MEMORIA"),
        fact("Mensajes", memory.messages.to_string()),
    ];
    lines.push(fact("Cortes de contexto", memory.context_cuts.to_string()));
    if memory.compactions > 0 {
        lines.push(fact("Compactaciones observadas", memory.compactions.to_string()));
    } else {
        lines.push(muted("Sin compactaciones observadas."));
    }
    lines.push(fact("Hechos fijados", memory.facts.len().to_string()));
    for fact_text in &memory.facts {
        lines.push(fact("·", fact_text.clone()));
    }
    lines.push(heading("SECUENCIA DE MODELOS"));
    if memory.models.is_empty() {
        lines.push(muted("Sin modelos observados en esta conversación."));
    } else {
        lines.extend(
            memory
                .models
                .iter()
                .map(|model| fact("Modelo", model.clone())),
        );
    }
    lines.push(heading("PENDIENTES"));
    if memory.pending.is_empty() {
        lines.push(muted("Sin tareas pendientes observadas."));
    } else {
        lines.extend(memory.pending.iter().map(|task| fact("·", task.clone())));
    }
    lines
}

fn heading(label: &str) -> Line<'static> {
    Line::from(Span::styled(
        label.to_owned(),
        Style::new()
            .fg(theme::LAVENDER)
            .add_modifier(Modifier::BOLD),
    ))
}

fn fact(label: &str, value: String) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label}: "), Style::new().fg(theme::MUTED)),
        Span::styled(value, Style::new().fg(theme::TEXT)),
    ])
}

fn muted(label: &str) -> Line<'static> {
    Line::from(Span::styled(
        label.to_owned(),
        Style::new().fg(theme::MUTED),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_cycles_general_agent_memory_and_back() {
        assert_eq!(View::default().next(), View::Agent);
        assert_eq!(View::Agent.next(), View::Memory);
        assert_eq!(View::Memory.next(), View::General);
    }

    #[test]
    fn memory_lines_show_only_observed_facts_and_preserve_unknown_empty_sections() {
        let memory = InspectorMemory {
            messages: 4,
            context_cuts: 1,
            compactions: 2,
            facts: vec!["repo: cielo".to_owned()],
            models: vec!["model-a".to_owned(), "model-b".to_owned()],
            pending: vec!["run checks".to_owned()],
        };
        let text = lines_text(memory_lines(&memory));
        assert!(text.contains("Mensajes: 4"));
        assert!(text.contains("Cortes de contexto: 1"));
        assert!(text.contains("Compactaciones observadas: 2"));
        assert!(text.contains("repo: cielo"));
        assert!(text.contains("model-a") && text.contains("model-b"));
        assert!(text.contains("run checks"));

        let empty = lines_text(memory_lines(&InspectorMemory::default()));
        assert!(empty.contains("Sin modelos observados"));
        assert!(empty.contains("Sin tareas pendientes observadas"));
    }

    fn lines_text(lines: Vec<Line<'static>>) -> String {
        lines
            .into_iter()
            .map(|line| {
                line.spans
                    .into_iter()
                    .map(|span| span.content.to_string())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}
