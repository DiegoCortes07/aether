//! Compact presentation of the global queue and observed resource headroom.

use crate::tui::coordinator::Snapshot;
use crate::tui::theme;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

pub(in crate::tui) fn render(frame: &mut Frame, area: Rect, snapshot: &Snapshot) {
    let block = theme::panel("Coordinador", theme::Halo::Idle);
    let inner = block.inner(area);
    frame.render_widget(
        Paragraph::new(lines(snapshot, inner.width, inner.height))
            .block(block),
        area,
    );
}

pub(super) fn lines(snapshot: &Snapshot, width: u16, height: u16) -> Vec<Line<'static>> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    if !snapshot.active {
        return vec![Line::from(Span::styled(
            "Sin actividad",
            Style::new().fg(theme::MUTED),
        ))];
    }
    let jobs = snapshot
        .jobs
        .map_or_else(|| "?".to_owned(), |n| n.to_string());
    let capacity = snapshot
        .capacity
        .map_or_else(|| "?".to_owned(), |n| n.to_string());
    let name = snapshot.profile.as_deref().unwrap_or("Perfil");
    let summary = if width < 34 {
        format!("{name} {jobs}/{capacity}")
    } else {
        format!("{name} · {jobs}/{capacity} trabajos")
    };
    let mut lines = vec![Line::from(summary)];
    let mut resources = Vec::new();
    if let Some(cpu) = snapshot.cpu {
        resources.push(format!("CPU {cpu}%"));
    }
    if let Some(mb) = snapshot.available_mb {
        resources.push(if width < 50 { format!("R{}G", mb / 1024) } else { format!("RAM libre {}", amount(mb)) });
    }
    if let Some(mb) = snapshot.disk_free_mb {
        resources.push(if width < 50 { format!("D{}G", mb / 1024) } else { format!("Disco libre {}", amount(mb)) });
    }
    if !resources.is_empty() {
        lines.push(Line::from(resources.join(if width < 50 { " " } else { " · " })));
    }
    if snapshot.queue.is_empty() {
        lines.push(Line::from(Span::styled(
            "Cola vacía",
            Style::new().fg(theme::MUTED),
        )));
    } else {
        for job in snapshot
            .queue
            .iter()
            .take(usize::from(height).saturating_sub(lines.len()).max(1))
        {
            let mut text = if width < 34 {
                format!("{} {}", job.agent.chars().take(8).collect::<String>(), job.state)
            } else {
                format!("{} · {} · {}", job.agent, job.state, job.kind)
            };
            if job.state == "en espera" {
                if let Some(ms) = job.wait_ms {
                    text.push_str(&format!(" · {}s", ms / 1_000));
                }
            }
            lines.push(Line::from(text));
        }
    }
    lines.truncate(usize::from(height));
    lines
}

fn amount(mb: u64) -> String {
    if mb >= 1024 {
        format!("{} GiB", mb / 1024)
    } else {
        format!("{mb} MiB")
    }
}
