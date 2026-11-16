//! The legend of the sky (tui-constelacion S8): `?` in navigation opens it over the panels, any key or click closes it.
//! Render layer only: the key machine owns when it is open (`keys::Modal::Legend`) and the mouse rules say that a click
//! closes it (`mouse.rs`); nothing here reads the radar.
//!
//! ```text
//! ╭ Leyenda ──────────────────────────────────────────────────╮
//! │  ✻ claude               una sesión que trabaja             │
//! │  ◈ deepseek 50 min      una en reposo, y hace cuánto       │
//! │  espera permiso · 3 min necesita tu respuesta              │
//! │  error · 4 min          terminó con un error               │
//! │  ∗                      un subagente (rubí: falló)         │
//! │  ·                      une las sesiones de un proyecto    │
//! │  proyecto · 2 sesiones  un proyecto plegado                │
//! ╰ cualquier tecla cierra ───────────────────────────────────╯
//! ```
//!
//! The calm rule of the sky (S1) leaves the radar without a legend on its border, so this window is where its marks are
//! named. Each row is a sample and what it means. The samples are not copies of the sky's look: they are sample sessions
//! drawn by the functions the sky itself draws with (`sky::star`, `sky::alert`, `sky::orbit`, `sky::link`,
//! `sky::project`), so a change of the sky changes its legend and the two cannot disagree. The sessions are examples
//! (a Claude at work, a DeepSeek that rests), not readings: nothing of the user's radar is shown here.
//!
//! The window is as wide as the approved mock-up, centred in the body between the telemetry bar and the input row like
//! the provider picker, with the lavender halo of a floating window. The panels under it are not dimmed: the sky it
//! explains stays readable beside it. In a body smaller than the window it takes the whole body in that direction and
//! its rows are cut at the edge, never wrapped.
use super::radar::{state_word, RadarRow};
use super::{sky, theme};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use ratatui::Frame;

#[cfg(test)]
mod tests;

const TITLE: &str = "Leyenda";
/// The bottom border: the one thing to know about the window.
const CLOSE_HINT: &str = "cualquier tecla cierra";
/// The whole window, borders included, as the mock-up of S8 draws it.
const WIDTH: u16 = 62;
const MINUTE_MS: u64 = 60_000;

/// A sample session for the sky's own drawing functions: only what they read is filled.
fn sample(agent: &str, depth: usize, state: &'static str, age_min: u64) -> RadarRow {
    RadarRow {
        id: String::new(),
        depth,
        agent: agent.to_owned(),
        source: None,
        project: None,
        model: None,
        state,
        word: state_word(state),
        age_ms: age_min * MINUTE_MS,
        open_tools: 0,
        role: None,
    }
}

/// The rows of the legend: a sample of each mark of the sky, drawn as the sky draws it when it is not selected (its
/// two-cell gutter included, which is the left margin of the window), and what the mark means.
pub(super) fn rows() -> Vec<(Vec<Span<'static>>, &'static str)> {
    // What stands under a star, or alone in the sky, starts where a star's glyph does: after the gutter.
    let under = |mark: Option<Span<'static>>| std::iter::once(Span::raw("  ")).chain(mark).collect::<Vec<_>>();
    vec![
        (sky::star(&sample("claude", 0, "working", 0), &[], false, false), "una sesión que trabaja"),
        (sky::star(&sample("deepseek", 0, "idle", 50), &[], false, false), "una en reposo, y hace cuánto"),
        (under(sky::alert(&sample("codex", 0, "waiting-permission", 3))), "necesita tu respuesta"),
        (under(sky::alert(&sample("agy", 0, "error", 4))), "terminó con un error"),
        (under(Some(sky::orbit(&sample("claude", 1, "working", 0), false))), "un subagente (rubí: falló)"),
        (under(Some(sky::link())), "une las sesiones de un proyecto"),
        (sky::project("proyecto", Some(2), false, false), "un proyecto plegado"),
    ]
}

/// The rows as lines: every explanation starts at the same column, one cell after the widest sample, in quiet text.
fn lines() -> Vec<Line<'static>> {
    let rows = rows();
    let width = |sample: &[Span]| sample.iter().map(Span::width).sum::<usize>();
    let column = rows.iter().map(|(sample, _)| width(sample)).max().unwrap_or(0) + 1;
    rows.into_iter()
        .map(|(mut spans, what)| {
            spans.push(Span::raw(" ".repeat(column - width(&spans))));
            spans.push(Span::styled(what, Style::new().fg(theme::MUTED)));
            Line::from(spans)
        })
        .collect()
}

/// Where the window sits inside `body` (the area between the telemetry bar and the input row): centred, `WIDTH` wide
/// and as tall as its rows, never larger than `body`.
pub(super) fn area(body: Rect) -> Rect {
    let width = WIDTH.min(body.width);
    let height = u16::try_from(rows().len() + 2).unwrap_or(u16::MAX).min(body.height);
    Rect::new(body.x + (body.width - width) / 2, body.y + (body.height - height) / 2, width, height)
}

/// Draws the legend over whatever `body` shows: only the cells of its own window change.
pub(super) fn render(frame: &mut Frame, body: Rect) {
    let area = area(body);
    let block = theme::panel(TITLE, theme::Halo::Lavender).title_bottom(Span::styled(format!(" {CLOSE_HINT} "), Style::new().fg(theme::MUTED)));
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines()).block(block).style(Style::new().fg(theme::TEXT).bg(theme::SURFACE)), area);
}
