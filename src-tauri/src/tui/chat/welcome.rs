//! What a new chat shows before anything is said: what AETHER can do, as things a person would type, and the commands
//! that do the same (2026-12-01: «hay información referente a las acciones que puede realizar aether que podríamos
//! mostrar al usuario»). It goes as soon as anything is said, and it never pushes the conversation: it is drawn only
//! where the conversation would be, and only the sections that fit.
//!
//! Every command named is looked up in the command table (`commands::find`), so a command that is renamed or removed is
//! left out rather than shown wrong.

use super::{base, margin, AETHER_MARK, EMPTY_HINT, INDENT, LAVENDER, MARGIN, MUTED, NIGHT, TEXT};
use crate::tui::{commands, last, theme};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

/// One kind of thing AETHER does: its name, an example of asking for it in words, and the commands that do it.
struct Section {
    label: &'static str,
    example: &'static str,
    commands: &'static [&'static str],
}

const SECTIONS: [Section; 5] = [
    Section { label: "Agentes", example: "«crea un agente para arreglar la vista y otro para revisar cómo responde AETHER»", commands: &["new", "agents", "send", "stop"] },
    Section { label: "Seguimiento", example: "«muéstrame qué hace cada agente y quién espera mi permiso»", commands: &["tail", "approve", "watch", "alerts"] },
    Section { label: "Misiones", example: "«despacha una misión en <repo> para …»: rama y worktree aparte, tú decides si se integra", commands: &["mission", "missions", "diff", "merge"] },
    Section { label: "Proyecto", example: "«revisa el README de <carpeta> y dime qué falta» · leo, busco y compruebo", commands: &["project", "recommend", "worktrees", "memory"] },
    Section { label: "Esta charla", example: "elige el modelo de AETHER, activa el modo plan o deshaz su último cambio", commands: &["model", "plan", "undo", "export"] },
];

/// What heads the guide, under the line every new chat starts with.
const LEAD: &str = "Pídelo con tus palabras: antes de actuar te muestro una tarjeta para que confirmes.";
const CLOSE: &str = "escribe / para buscar un comando · /help los lista todos · ? los atajos";

/// The column the examples and the commands start at.
const LABEL: usize = 13;

/// The rows of a new chat at `width` columns, at most `height` of them: the quiet line it always had, then the guide's
/// sections while they fit whole.
pub(super) fn lines(width: usize, height: usize) -> Vec<Line<'static>> {
    let room = width.saturating_sub(2 * MARGIN);
    let text_room = room.saturating_sub(INDENT).max(1);
    let mut out = vec![first_line(text_room)];
    // Narrow or short: the quiet line alone, as before.
    if room < LABEL + 20 || height < 8 { return out; }
    let lead = lead_lines(LEAD, text_room, Style::new().fg(MUTED).bg(NIGHT));
    let close = lead_lines(CLOSE, text_room, Style::new().fg(MUTED).bg(NIGHT));
    let mut body: Vec<Line<'static>> = Vec::new();
    for section in &SECTIONS {
        let rows = section_lines(section, text_room);
        // Room for what is already there, this section, a blank row before the close and the close itself.
        if 1 + lead.len() + 1 + body.len() + rows.len() + 1 + close.len() > height { break; }
        body.extend(rows);
    }
    if body.is_empty() { return out; }
    out.extend(lead);
    out.push(Line::default());
    out.extend(body);
    out.push(Line::default());
    out.extend(close);
    out
}

/// A small constellation in the negative space, never in place of an example or command.
pub(super) const SKY: &str = "    ·   ✧──╱✦   ·";

fn first_line(room: usize) -> Line<'static> {
    let mut spans = vec![margin(), Span::styled(AETHER_MARK, base().fg(LAVENDER).add_modifier(Modifier::BOLD))];
    spans.extend(last::wrap(EMPTY_HINT, room).into_iter().take(1).map(|l| Span::styled(l, Style::new().fg(MUTED).bg(NIGHT))));
    if room >= super::cells(EMPTY_HINT) + super::cells(SKY) {
        let phase = super::sky_phase();
        // Only the light travels; the hint and the stars never shift columns.
        for (i, c) in SKY.chars().enumerate() {
            let distance = i.abs_diff(phase);
            let ink = if distance <= 1 { super::STRONG } else if distance <= 4 { LAVENDER } else { MUTED };
            spans.push(Span::styled(c.to_string(), base().fg(ink)));
        }
    }
    Line::from(spans)
}

/// `text` wrapped under the mark of the first line.
fn lead_lines(text: &str, room: usize, style: Style) -> Vec<Line<'static>> {
    last::wrap(text, room).into_iter().map(|l| Line::from(vec![margin(), Span::styled(" ".repeat(INDENT), base()), Span::styled(l, style)])).collect()
}

/// A section: its label lit, its example in words, and under the example its commands, each as it is typed.
fn section_lines(section: &Section, room: usize) -> Vec<Line<'static>> {
    let column = room.saturating_sub(LABEL).max(1);
    let lead = || vec![margin(), Span::styled(" ".repeat(INDENT), base())];
    let mut out = Vec::new();
    for (i, chunk) in last::wrap(section.example, column).into_iter().enumerate() {
        let mut spans = lead();
        let label = if i == 0 { format!("{:<LABEL$}", section.label) } else { " ".repeat(LABEL) };
        let label_style = if i == 0 { base().fg(LAVENDER).add_modifier(Modifier::BOLD) } else { base() };
        spans.extend([Span::styled(label, label_style), Span::styled(chunk, base().fg(TEXT).add_modifier(Modifier::ITALIC))]);
        out.push(Line::from(spans));
    }
    let typed: Vec<String> = section.commands.iter().filter_map(|name| commands::find(name)).map(|c| format!("/{}", c.name)).collect();
    if !typed.is_empty() {
        let mut spans = lead();
        spans.push(Span::styled(" ".repeat(LABEL), base()));
        let mut used = 0;
        for (i, command) in typed.iter().enumerate() {
            let gap = if i == 0 { 0 } else { 2 };
            if used + gap + command.chars().count() > column { break; }
            if gap > 0 { spans.push(Span::styled("  ", base())); }
            spans.push(Span::styled(command.clone(), base().fg(theme::CYAN)));
            used += gap + command.chars().count();
        }
        out.push(Line::from(spans));
    }
    out
}

/// The command each section names, as the guide types it: for a test that every one is real.
#[cfg(test)]
pub(super) fn named_commands() -> Vec<&'static str> {
    SECTIONS.iter().flat_map(|s| s.commands.iter().copied()).collect()
}
