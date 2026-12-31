//! Live engine feedback is a projection of the current turn, not another
//! transcript. It never reads the provider, arguments or tool output.
use super::{
    base, breathing_star, cells, doing, margin, receipts, theme, tool_cell_clip,
    Activity, Line, Modifier, Span, MARGIN, MUTED,
};
use crate::aether::EngineStep;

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
    let key = if activity.cancelling { "" } else { " Ctrl+X" };
    let mut phase = format!(" {words}…");
    let mut counter = format!("  {}", label(step, false));
    let clock = receipts::clock(activity.secs);
    let mut prefix = "  ·  Turno ";
    let budget = room.saturating_sub(cells(key));
    let fits = |phase: &str, counter: &str, prefix: &str| {
        cells(phase) + cells(counter) + cells(prefix) + cells(&clock) <= budget
    };
    if !fits(&phase, &counter, prefix) { prefix = "  "; }
    if !fits(&phase, &counter, prefix) {
        counter = format!(" {}", label(step, true));
        prefix = " ";
    }
    if !fits(&phase, &counter, prefix) {
        let verb = match activity.state {
            _ if activity.cancelling => "Cancelando",
            "resultado" => "Esperando",
            "herramienta" => "Ejecutando",
            "hablando" => "Escribiendo",
            "esperando" | "peligro" => "Tu respuesta",
            _ => words,
        };
        phase = format!(" {verb}…");
    }
    let phase = tool_cell_clip(&phase, room);
    room -= cells(&phase);
    spans.push(Span::styled(phase, base().fg(accent)));
    if cells(&counter) > room { return Line::from(spans); }
    room -= cells(&counter);
    spans.push(Span::styled(counter, base().fg(theme::TEXT).add_modifier(Modifier::BOLD)));
    let stamp = cells(prefix) + cells(&clock);
    if stamp <= room {
        room -= stamp;
        spans.push(Span::styled(prefix, quiet));
        spans.push(Span::styled(clock, base().fg(theme::NEUTRAL)));
    }
    if !activity.cancelling {
        let full = "  ·  Ctrl+X para cancelar";
        if cells(full) <= room { spans.push(Span::styled(full, quiet)); }
        else if cells(key) <= room { spans.push(Span::styled(key, quiet)); }
    }
    Line::from(spans)
}
