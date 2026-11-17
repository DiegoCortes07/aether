//! The legend of the sky (tui-constelacion S8): the first section of the help window (`help.rs`, terminal-manager S10),
//! which `?` in navigation or F1 opens over the panels. Render pieces only: the key machine owns when the window is open
//! (`keys::Modal::Legend`) and nothing here reads the radar.
//!
//! ```text
//!   ✻ claude               una sesión que trabaja
//!   ◈ deepseek 50 min      una en reposo, y hace cuánto
//!   espera permiso · 3 min necesita tu respuesta
//!   error · 4 min          terminó con un error
//!   ∗                      un subagente (rubí: falló)
//!   ·                      une las sesiones de un proyecto
//!   proyecto · 2 sesiones  un proyecto plegado
//!   ◆ ✕                    te necesita: espera permiso o falló
//!   •                      algo nuevo que aún no has visto
//! ```
//!
//! The calm rule of the sky (S1) leaves the radar without a legend on its border, so this section is where its marks are
//! named. Each row is a sample and what it means. The samples are not copies of the sky's look: they are sample sessions
//! drawn by the functions the sky itself draws with (`sky::star`, `sky::alert`, `sky::orbit`, `sky::link`,
//! `sky::project`, `sky::badge`, `sky::unread`), so a change of the sky changes its legend and the two cannot disagree. The sessions are examples
//! (a Claude at work, a DeepSeek that rests), not readings: nothing of the user's radar is shown here.
use super::radar::{state_word, RadarRow};
use super::{sky, theme};
use ratatui::style::Style;
use ratatui::text::{Line, Span};

#[cfg(test)]
mod tests;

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
        unread: false,
        alias: None,
    }
}

/// The rows of the legend: a sample of each mark of the sky, drawn as the sky draws it when it is not selected (its
/// two-cell gutter included, which is the left margin of the section), and what the mark means.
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
        // terminal-manager S8: the badge of a session that needs the user, and the «unread» dot.
        (
            under(sky::badge(&sample("codex", 0, "waiting-permission", 3))).into_iter().chain([Span::raw(" ")]).chain(sky::badge(&sample("agy", 0, "error", 4))).collect(),
            "te necesita: espera permiso o falló",
        ),
        (under(Some(sky::unread())), "algo nuevo que aún no has visto"),
    ]
}

/// The rows as lines: every explanation starts at the same column, one cell after the widest sample, in quiet text.
pub(super) fn lines() -> Vec<Line<'static>> {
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
