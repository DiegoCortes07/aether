//! The pending work of the chat as a constellation: what AETHER still has to do, and the messages waiting their turn,
//! drawn beside the figure with the sky's own material. Pure: the tasks, how many of them are queued messages, the
//! frame of the running turn and a room in cells go in; rows come out. What is pending and when it changes is the
//! panel's (`Panel::pending_tasks`); this module only draws it.
//!
//! The picture. A heading with how many there are, then one star per task, in the order they will run, joined from the
//! first to the last by a thin line: the path the work follows across the sky.
//!
//! ```text
//! ✦ Pendientes · 4
//! ✦─ Leer el módulo del selector
//! │
//! ·─ Escribir las pruebas
//! │
//! ·─ Actualizar la documentación
//! ┊
//! ◌  revisa también el modo oscuro
//! ```
//!
//! The first star is the task in course: it is the bright one and its text is in the bright ink. Every task after it is
//! a small dim star. A message waiting in the queue is a hollow star reached by a dotted line: it is not AETHER's work
//! yet. With too little height for a line between the stars the same constellation folds into a branch, and what does
//! not fit is counted on its last row, so the heading and the task in course are always there:
//!
//! ```text
//! ✦ Pendientes · 6
//! ✦─ Leer el módulo del selector
//! ├· Escribir las pruebas
//! ├· Actualizar la documentación
//! ╰┄ y 3 más
//! ```
//!
//! The one animation. While a turn runs the star of the task in course twinkles: it goes through `TWINKLE`, one glyph
//! every `TWINKLE_FRAMES` frames of the turn's own clock (`tui::motion`: no clock of its own, so it never wakes the
//! loop by itself and is still at rest). Between two frames that one cell is all that changes. A queued message never
//! twinkles: nothing is working on it.
//!
//! Width. No row is ever wider than the room: a task is one line, its whitespace folded, cut with «…».
//!
//! Colour. Every colour is one of `theme`'s or a mix of two of them over the night, so `/theme` recolours it.

use crate::tui::universe::NIGHT;
use crate::tui::{commands, last, theme};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

pub(in crate::tui::chat) mod plan;
pub(super) mod progress;

#[cfg(test)]
mod tests;

/// What heads the list.
pub(super) const TITLE: &str = "Pendientes";
/// The star of the heading and of the task in course at rest.
const STAR: &str = "✦";
/// What the star of the task in course goes through while a turn runs: bright, lighter, small, lighter again.
const TWINKLE: [&str; 4] = ["✦", "✧", "⋆", "✧"];
/// How many animation frames (`motion::FRAME`, 100 ms) each glyph of `TWINKLE` lasts: a slow twinkle, two a second.
const TWINKLE_FRAMES: usize = 5;
/// The star of a task that waits its turn, and of a message waiting in the queue.
const DOT: &str = "·";
const HOLLOW: &str = "◌";
/// The cells a row's star and its link take before the task's text.
const LEAD: usize = 3;

/// What is pending, as the panel holds it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pending<'a> {
    /// Every pending task in the order it will run: the engine's first, then the messages waiting in the queue.
    pub(super) tasks: &'a [String],
    /// How many of the last `tasks` are messages waiting in the queue.
    pub(super) queued: usize,
    /// The animation frame of the running turn; `None` at rest, when nothing twinkles.
    pub(super) frame: Option<usize>,
}

impl Pending<'_> {
    /// Whether task `i` is a message waiting in the queue.
    fn is_queued(&self, i: usize) -> bool {
        i >= self.tasks.len().saturating_sub(self.queued)
    }
}

fn ink(color: Color) -> Style {
    Style::new().fg(color).bg(NIGHT)
}

/// The colour of what joins the stars.
fn thread() -> Style {
    ink(theme::FAINT)
}

/// The heading: the star, the title and how many tasks are pending.
pub(super) fn heading(count: usize) -> Vec<Span<'static>> {
    vec![
        Span::styled(format!("{STAR} "), ink(theme::LAVENDER)),
        Span::styled(TITLE, ink(theme::NEUTRAL).add_modifier(Modifier::BOLD)),
        Span::styled(format!(" · {count}"), ink(theme::MUTED)),
    ]
}

/// The star of the task in course at `frame` of the running turn (`None`: at rest), with the style it wears: the
/// brighter the glyph, the brighter its colour.
fn lit(frame: Option<usize>) -> Span<'static> {
    let glyph = frame.map_or(STAR, |frame| TWINKLE[(frame / TWINKLE_FRAMES) % TWINKLE.len()]);
    let style = match glyph {
        "✦" => ink(theme::LAVENDER).add_modifier(Modifier::BOLD),
        "✧" => ink(theme::LAVENDER),
        _ => ink(theme::mix(NIGHT, theme::LAVENDER, 0.6)),
    };
    Span::styled(glyph, style)
}

/// A task as one line of at most `room` cells: its control characters removed, its whitespace folded, cut with «…».
fn said(task: &str, room: usize) -> String {
    commands::clip(&last::sanitize(task).split_whitespace().collect::<Vec<_>>().join(" "), room)
}

/// The rows of the pending list in `width` cells and at most `height` rows, the heading first. Nothing without tasks or
/// without room. With room for a line between the stars the constellation is drawn open; else it folds into a branch
/// and the tasks that do not fit are counted on its last row.
pub(super) fn lines(pending: Pending, width: usize, height: usize) -> Vec<Line<'static>> {
    let count = pending.tasks.len();
    if count == 0 || height == 0 || width == 0 {
        return Vec::new();
    }
    let cut = |spans: Vec<Span<'static>>| {
        // The heading and the count of what is left over are cut like a task: no row is wider than the room.
        let mut room = width;
        let mut out = Vec::new();
        for span in spans {
            let text = commands::clip(&span.content, room);
            room -= text.chars().count();
            if !text.is_empty() {
                out.push(Span::styled(text, span.style));
            }
        }
        Line::from(out)
    };
    let mut out = vec![cut(heading(count))];
    let room = height - 1;
    let open = 2 * count - 1 <= room;
    // Folded, one row is kept for the count of what does not fit.
    let shown = if open || count <= room { count } else { room.saturating_sub(1) };
    let text_room = width.saturating_sub(LEAD);
    for (i, task) in pending.tasks.iter().enumerate().take(shown) {
        let queued = pending.is_queued(i);
        let in_course = i == 0 && !queued;
        let text = Span::styled(said(task, text_room), ink(if in_course { theme::TEXT } else { theme::MUTED }));
        let hollow = || Span::styled(HOLLOW, ink(theme::mix(NIGHT, theme::CYAN, 0.6)));
        let dot = || Span::styled(DOT, ink(theme::NEUTRAL));
        let lead = match (in_course, queued, open || i == 0) {
            (true, ..) => vec![lit(pending.frame), Span::styled("─ ", ink(theme::mix(NIGHT, theme::LAVENDER, 0.5)))],
            (_, true, true) => vec![hollow(), Span::styled("  ", thread())],
            (_, false, true) => vec![dot(), Span::styled("─ ", thread())],
            // Folded: the branch reaches the star; its last row closes it.
            (_, queued, false) => {
                let branch = if i + 1 == count { "╰" } else { "├" };
                vec![Span::styled(branch, thread()), if queued { hollow() } else { dot() }, Span::styled(" ", thread())]
            }
        };
        out.push(cut(lead.into_iter().chain(std::iter::once(text)).collect()));
        if open && i + 1 < count {
            // The line to the next star; dotted towards a message that only waits in the queue.
            out.push(cut(vec![Span::styled(if pending.is_queued(i + 1) { "┊" } else { "│" }, thread())]));
        }
    }
    if shown < count && room > 0 {
        out.push(cut(vec![Span::styled("╰┄ ", thread()), Span::styled(format!("y {} más", count - shown), ink(theme::MUTED))]));
    }
    out
}
