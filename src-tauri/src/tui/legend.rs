//! The legend of the radar (tui-constelacion S8, tui-remodel S1): the first section of the help window (`help.rs`,
//! terminal-manager S10), which `?` in navigation or F1 opens over the panels. Render pieces only: the key machine owns
//! when the window is open (`keys::Modal::Legend`) and nothing here reads the radar.
//!
//! ```text
//!   ● ✻ claude        trabajando  <1m  una sesión que trabaja
//!   ⚙ ⬡ codex         ejecutando  <1m  ejecuta una herramienta
//!   ◆ ϟ opencode  espera permiso   3m  necesita tu respuesta
//!   ✕ ✦ agy            con error   4m  terminó con un error
//!   ○ ◈ deepseek       en reposo  50m  en reposo, y hace cuánto
//!   +2                                 subagentes: se listan al seleccionar su sesión
//!   •                                  algo nuevo que aún no has visto
//!   proyecto · 2 sesiones              un proyecto plegado
//! ```
//!
//! The radar has no legend on its border, so this section is where its marks are named. Each row is a sample and what
//! it means. The samples are not copies of the list's look: they are sample sessions drawn by the functions the list
//! itself draws with (`roster::roster`, `roster::kids`, `roster::unread`, `roster::project`), so a change of the list
//! changes its legend and the two cannot disagree. The sessions are examples (a Claude at work, a DeepSeek that rests),
//! not readings: nothing of the user's radar is shown here.
use super::radar::{state_word, RadarRow};
use super::tree::TreeLine;
use super::{nick, roster, theme};
use ratatui::style::Style;
use ratatui::text::{Line, Span};

#[cfg(test)]
mod tests;

const MINUTE_MS: u64 = 60_000;

/// A sample session for the list's own drawing functions: only what they read is filled.
fn sample(agent: &str, depth: usize, state: &'static str, age_min: u64) -> RadarRow {
    RadarRow {
        id: String::new(),
        depth,
        agent: agent.to_owned(),
        source: None,
        cloud_profile: None,
        project: None,
        model: None,
        state,
        word: state_word(state),
        age_ms: age_min * MINUTE_MS,
        open_tools: 0,
        role: None,
        unread: false,
        alias: None,
        done: false,
        tool: None,
        nick: None,
        task: None,
    }
}

/// The sample sessions, one per state the list says in its own colour.
const SESSIONS: [(&str, &str, u64, &str); 6] = [
    ("claude", "working", 0, "una sesión que trabaja"),
    ("codex", "running-tool", 0, "ejecuta una herramienta"),
    ("opencode", "waiting-permission", 3, "necesita tu permiso"),
    ("claude", "waiting-answer", 2, "te hizo una pregunta"),
    ("agy", "error", 4, "terminó con un error"),
    ("deepseek", "idle", 50, "en reposo, y hace cuánto"),
];

/// The chips of the panel (`nick::chip`): the glyph, a state it is drawn in (its colour only reinforces it) and what it says.
const CHIPS: [(&str, &str, &str); 8] = [
    (nick::EDIT, "working", "edita"),
    (nick::SEARCH, "working", "lee o busca"),
    (nick::COMMAND, "working", "ejecuta un comando"),
    (nick::PAUSE, "waiting-permission", "espera tu permiso"),
    (nick::ASK, "waiting-answer", "espera tu respuesta"),
    (nick::REST, "idle", "reposo"),
    (nick::ERROR, "error", "error"),
    (nick::TOOL, "running-tool", "otra herramienta"),
];

/// The rows of the legend: a sample of each mark of the radar, drawn as the list draws it when it is not selected (its
/// two-cell gutter included, which is the left margin of the section), and what the mark means.
pub(super) fn rows() -> Vec<(Vec<Span<'static>>, &'static str)> {
    // What stands alone starts where a row's state glyph does: after the gutter.
    let alone = |mark: Span<'static>| vec![Span::raw("  "), mark];
    // The sample sessions as one list, so their columns line up as they do on the radar: as narrow as they can be.
    let tree: Vec<TreeLine> = SESSIONS.iter().map(|(agent, state, age, _)| TreeLine::Session { row: sample(agent, 0, state, *age), last: false }).collect();
    let listed = roster::roster(&tree, None, roster::natural_width(&tree));
    let mut rows: Vec<(Vec<Span<'static>>, &'static str)> = listed.marks.into_iter().zip(SESSIONS).map(|(mark, (.., what))| (mark.spans, what)).collect();
    let kid = sample("claude", 1, "working", 0);
    // A session with a nickname and an open tool, drawn by the list: «programa·apodo» and its chip after it.
    let named = RadarRow { nick: Some("tests".into()), tool: Some("Edit".into()), ..sample("claude", 0, "working", 0) };
    let named = [TreeLine::Session { row: named, last: false }];
    let listed = roster::roster(&named, None, roster::natural_width(&named));
    rows.extend(listed.marks.into_iter().map(|mark| (mark.spans, "apodo (programa·apodo) y lo que hace")));
    for (glyph, state, what) in CHIPS {
        rows.push((alone(roster::chip_span(glyph, state, false)), what));
    }
    rows.push((alone(roster::kids(&[&kid, &kid], false)), "subagentes: se listan al seleccionar su sesión"));
    rows.push((alone(roster::unread()), "algo nuevo que aún no has visto"));
    rows.push((roster::project("proyecto", Some(2), false, false), "un proyecto plegado"));
    rows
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
