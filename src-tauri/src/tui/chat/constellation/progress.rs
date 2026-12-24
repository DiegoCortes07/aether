//! One bounded, scroll-independent view of the active plan. The worker and
//! the transcript remain the only sources of truth for outcomes.
use super::theme;
use super::super::{cells, tool_cell_clip, tool_ui_text};
use crate::aether::agent_integration::{Stage, Step};
use crate::tui::universe::NIGHT;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

#[derive(PartialEq, Eq)]
pub(super) enum Role { Active, Waiting, Pending, Complete, Other }

pub(super) struct Item {
    pub label: String,
    pub glyph: &'static str,
    pub color: Color,
    pub role: Role,
}

pub(in crate::tui::chat) fn integration_lines(steps: &[Step], width: usize, rows: usize) -> Vec<Line<'static>> {
    let items: Vec<_> = steps.iter().map(|step| {
        let (glyph, color, role) = match step.stage {
            Stage::Done => ("✓", theme::EMERALD, Role::Complete),
            Stage::Partial => ("◐", theme::AMBER, Role::Other),
            Stage::Failed => ("×", theme::RUBY, Role::Other),
            Stage::Skipped => ("–", theme::MUTED, Role::Other),
            Stage::Running => ("◉", theme::CYAN, Role::Active),
            Stage::Waiting => ("◌", theme::AMBER, Role::Waiting),
            Stage::Pending => ("○", theme::MUTED, Role::Pending),
        };
        let mut label = step.title.clone();
        if matches!(step.stage, Stage::Running | Stage::Failed | Stage::Partial) && !step.detail.trim().is_empty() {
            label.push_str(" · ");
            label.push_str(&tool_ui_text(&step.detail, 64));
        }
        Item { label, glyph, color, role }
    }).collect();
    lines(&heading("Integración de agentes", &items), &items, width, rows)
}

pub(super) fn heading(title: &str, items: &[Item]) -> String {
    let done = items.iter().filter(|s| s.role == Role::Complete).count();
    format!("{title} · {done}/{}", items.len())
}

/// Keep the current task and the next actionable task in view, even if
/// skipped projects separate them. Fill spare rows with the nearest history.
fn window(len: usize, room: usize, current: Option<usize>, next: Option<usize>) -> Vec<usize> {
    if room >= len { return (0..len).collect(); }
    let focus = current.unwrap_or(len - 1);
    let mut indices: Vec<_> = std::iter::once(focus).chain(next)
        .chain((0..focus).rev()).chain((focus + 1..len).filter(|i| Some(*i) != next))
        .take(room).collect();
    indices.sort_unstable();
    indices
}

pub(super) fn lines(title: &str, items: &[Item], width: usize, rows: usize) -> Vec<Line<'static>> {
    if items.is_empty() || width == 0 || rows == 0 { return Vec::new(); }
    let current = items.iter().position(|s| matches!(s.role, Role::Active | Role::Waiting))
        .or_else(|| items.iter().position(|s| s.role == Role::Pending));
    let next = current.and_then(|i| (i + 1..items.len()).find(|&j| items[j].role == Role::Pending));
    let label = |i: usize| {
        let prefix = if items[i].role == Role::Waiting { "Tu confirmación · " }
            else if Some(i) == current { "Ahora · " }
            else if Some(i) == next { "Siguiente · " }
            else { "" };
        tool_ui_text(&format!("{prefix}{}", items[i].label), 240)
    };
    let heading = tool_cell_clip(&format!("✦ {title}"), width);
    let mut out = Vec::new();
    if rows > 1 {
        out.push(Line::styled(heading, Style::new().fg(theme::LAVENDER).bg(NIGHT).add_modifier(Modifier::BOLD)));
    }
    if rows <= 2 {
        if let (Some(i), Some(j)) = (current, next) {
            let room = width.saturating_sub(3);
            let now = tool_cell_clip(&label(i), room / 2);
            let following = tool_cell_clip(&label(j), room.saturating_sub(cells(&now)));
            let compact = tool_cell_clip(&format!("{now} → {following}"), width);
            out.push(Line::styled(compact, Style::new().fg(theme::TEXT).bg(NIGHT)));
            return out;
        }
    }
    for i in window(items.len(), rows - out.len(), current, next) {
        let item = &items[i];
        let state = tool_cell_clip(&format!("{} ", item.glyph), width);
        let text = tool_cell_clip(&label(i), width.saturating_sub(cells(&state)));
        let mut style = Style::new().fg(theme::TEXT).bg(NIGHT);
        if item.role == Role::Complete { style = style.fg(theme::MUTED).add_modifier(Modifier::CROSSED_OUT); }
        else if Some(i) == current { style = style.add_modifier(Modifier::BOLD); }
        else if item.role == Role::Pending { style = style.fg(theme::MUTED); }
        out.push(Line::from(vec![Span::styled(state, Style::new().fg(item.color).bg(NIGHT)), Span::styled(text, style)]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_follows_the_live_project_past_the_top_three_and_skips_blocked_steps() {
        let mut steps: Vec<_> = (0..9).map(|i| Step {
            title: format!("Proyecto {i}"), detail: String::new(), stage: Stage::Done,
        }).collect();
        steps[6].stage = Stage::Running;
        steps[7].stage = Stage::Skipped;
        steps[8].stage = Stage::Pending;
        let text = |rows| integration_lines(&steps, 80, rows).iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
        let wide = text(4);
        assert!(wide.contains("6/9") && wide.contains("Proyecto 5") && wide.contains("Ahora · Proyecto 6")
            && wide.contains("Siguiente · Proyecto 8"), "{wide}");
        let short = text(3);
        assert!(short.contains("Ahora · Proyecto 6") && short.contains("Siguiente · Proyecto 8"), "{short}");
        steps[6].stage = Stage::Done;
        steps[8].stage = Stage::Waiting;
        let wait = integration_lines(&steps, 80, 2).iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
        assert!(wait.contains("confirmación") && wait.contains("Proyecto 8") && !wait.contains("Siguiente"), "{wait}");
    }

    #[test]
    fn progress_keeps_partial_and_skipped_visible_without_calling_them_done() {
        let steps = [
            Step { title: "Proyecto A".into(), stage: Stage::Done, detail: String::new() },
            Step { title: "Proyecto B".into(), stage: Stage::Running, detail: "validando".into() },
            Step { title: "Proyecto C".into(), stage: Stage::Partial, detail: "una rama sigue pendiente".into() },
            Step { title: "Proyecto D".into(), stage: Stage::Skipped, detail: String::new() },
            Step { title: "Proyecto E".into(), stage: Stage::Pending, detail: String::new() },
        ];
        let lines = integration_lines(&steps, 80, 6);
        assert_eq!(lines.len(), 6);
        assert!(lines[2].spans.iter().any(|span| span.content.contains("Ahora")));
        assert!(lines[5].spans.iter().any(|span| span.content.contains("Siguiente")));
        assert!(lines[1].spans.iter().any(|span| span.style.add_modifier.contains(Modifier::CROSSED_OUT)));
        assert!(lines[2..].iter().all(|line| line.spans.iter().all(|span| !span.style.add_modifier.contains(Modifier::CROSSED_OUT))));
        let mut failed = steps.clone();
        failed[2].stage = Stage::Failed;
        for width in 1..80 {
            for height in 1..=6 {
                let clipped = integration_lines(&failed, width, height);
                assert_eq!(clipped.len(), height);
                assert!(clipped.iter().all(|line| line.width() <= width));
                assert!(clipped.iter().filter(|line| line.to_string().contains('×')).all(|line|
                    line.spans.iter().all(|s| !s.style.add_modifier.contains(Modifier::CROSSED_OUT))));
            }
        }
        let compact = integration_lines(&steps, 60, 2);
        assert!(compact[1].spans[0].content.contains("Ahora") && compact[1].spans[0].content.contains("Siguiente"));
    }
}
