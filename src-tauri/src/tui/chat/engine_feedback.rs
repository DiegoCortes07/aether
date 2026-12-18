//! Live engine feedback is a projection of the current turn, not another
//! transcript. It never reads the provider, arguments or tool output.
use super::{
    base, breathing_star, cells, doing, elapsed, margin, theme, tool_cell_clip, tool_ui_text,
    Activity, Entry, Line, Panel, Span, MARGIN, MUTED,
};
use crate::aether::{turn_progress, EngineStep};

pub(super) fn label(step: EngineStep, compact: bool) -> String {
    match step {
        EngineStep::Model(n, max) if !compact => format!("Paso {n}/{max}"),
        EngineStep::Model(n, max) => format!("{n}/{max}"),
        EngineStep::Calls(n, max) if !compact => format!("Llamadas {n}/{max}"),
        EngineStep::Calls(n, max) => format!("Llam. {n}/{max}"),
    }
}

/// Shorten the words and clock together before giving up the counter or
/// cancel key. All widths are display cells, not bytes or scalar counts.
pub(super) fn line(activity: &Activity, step: EngineStep, width: usize) -> Line<'static> {
    let (words, accent) = doing(activity);
    let quiet = base().fg(MUTED);
    let mut spans = vec![margin(), breathing_star(activity.frame)];
    let mut room = width.saturating_sub(2 * MARGIN + 1);
    let key = if activity.cancelling { "" } else { "  Ctrl+X" };
    let mut phase = format!(" {words}…");
    let mut counter = format!("  {}", label(step, false));
    let mut clock = format!("  {}", elapsed(activity.secs));
    let budget = room.saturating_sub(cells(key));
    if cells(&phase) + cells(&counter) + cells(&clock) > budget {
        counter = format!("  {}", label(step, true));
    }
    if cells(&phase) + cells(&counter) + cells(&clock) > budget {
        let verb = match activity.state {
            _ if activity.cancelling => "Cancelando",
            "resultado" => "Esperando",
            "herramienta" => "Ejecutando",
            "hablando" => "Escribiendo",
            "esperando" | "peligro" => "Tu respuesta",
            _ => words,
        };
        phase = format!(" {verb}…");
        clock = if activity.secs < 60 { format!(" {}s", activity.secs) }
            else { format!(" {}:{:02}", activity.secs / 60, activity.secs % 60) };
    }
    let phase = tool_cell_clip(&phase, room);
    room -= cells(&phase);
    spans.push(Span::styled(phase, base().fg(accent)));
    for (part, style) in [(counter, base().fg(theme::NEUTRAL)), (clock, quiet)] {
        if cells(&part) > room { return Line::from(spans); }
        room -= cells(&part);
        spans.push(Span::styled(part, style));
    }
    if !activity.cancelling {
        if let Some(engine) = &activity.progress {
            let hint = format!("  {engine}");
            if cells(&hint) + cells(key) <= room {
                room -= cells(&hint);
                spans.push(Span::styled(hint, quiet));
            }
        }
        let full = "  ·  Ctrl+X para cancelar";
        if cells(full) <= room { spans.push(Span::styled(full, quiet)); }
        else if cells(key) <= room { spans.push(Span::styled(key, quiet)); }
    }
    Line::from(spans)
}

/// Reuse the grouped results of the real activity. Take the newest first
/// when space is scarce, then draw them in chronological order.
pub(super) fn recent(panel: &Panel, activity: &Activity, width: usize) -> Option<Line<'static>> {
    if activity.step.is_none() || activity.cancelling || panel.asking() { return None; }
    let quiet = base().fg(MUTED);
    let idle = activity.state == "pensando" && activity.progress.is_some() && panel.dispatch_refusal().is_none();
    let limit = idle.then(|| format!("Límite: {} s de inactividad", turn_progress::IDLE_TIMEOUT.as_secs()));
    let available = width.saturating_sub(2 * MARGIN);
    let mut room = available.saturating_sub(limit.as_ref().map_or(0, |s| cells(s) + 3));
    let mut tags = Vec::new();
    for entry in panel.live_entries() {
        let Entry::Tool { tool, ok, waiting: None, times, expanded, .. } = entry else { continue };
        if *expanded && panel.scroll_offset() == 0 { break; }
        let mut name = tool_ui_text(tool, 40);
        if *times > 1 { name.push_str(&format!(" ×{times}")); }
        let size = cells(&name) + 2;
        if size > room && (!tags.is_empty() || room < 8) { break; }
        let (mark, color) = if *ok { ("✓ ", theme::EMERALD) } else { ("✕ ", theme::RUBY) };
        let name = tool_cell_clip(&name, room.saturating_sub(2));
        tags.push([Span::styled(mark, base().fg(color)), Span::styled(name, quiet)]);
        room = room.saturating_sub(size + 3);
        if tags.len() == 3 { break; }
    }
    if tags.is_empty() && limit.is_none() { return None; }
    let mut spans = vec![margin()];
    for tag in tags.into_iter().rev() {
        if spans.len() > 1 { spans.push(Span::styled("   ", quiet)); }
        spans.extend(tag);
    }
    if let Some(limit) = limit {
        if spans.len() > 1 { spans.push(Span::styled("   ", quiet)); }
        spans.push(Span::styled(tool_cell_clip(&limit, available), quiet));
    }
    Some(Line::from(spans))
}
