//! Órbita: three columns with two seams between them and no box but the composer's. The rail's own geometry
//! (`layout::rail`), so its columns are resized and folded the same way, with the chat from the second row.
use super::*;
use crate::tui::quota::Said;
use crate::tui::scene::planet::{self, Orbit};

/// Rows the list of agents starts lower than the rail's, on a screen tall enough to give them.
const LIST_DROP: u16 = 2;
const LIST_DROP_FROM: u16 = 30;
/// The right column from which the planet is the large one, and the rows it needs over the quotas.
const BIG: (u16, u16) = (40, 48);
/// Cells the quotas keep clear on each side of the column.
const INSET: i32 = 2;

pub(super) fn panels(area: Rect, input_rows: u16) -> Option<layout::Panels> {
    let mut p = layout::rail(area, input_rows)?;
    let line = !p.quota.is_empty() && p.quota.height == 1 && !layout::columns::focused();
    if p.quota.height == 1 { p.quota.y = area.y; }
    // The row over the chat has the modes in force; without the right column, the quotas have the one over that.
    let top = area.y + u16::from(line);
    p.aether = Rect { y: top, height: p.aether.bottom().saturating_sub(top), ..p.aether };
    if area.height >= LIST_DROP_FROM && !p.radar.is_empty() {
        p.radar = Rect { y: p.radar.y + LIST_DROP, height: p.radar.height.saturating_sub(LIST_DROP), ..p.radar };
    }
    Some(p)
}

pub(super) fn render(frame: &mut Frame, view: &View) {
    let p = view.p;
    let tones = theme::tones();
    let navigating = view.state.focus == Focus::Navigation && view.state.modal.is_none();
    let mut sheet = Sheet::new(frame.buffer_mut(), view.area);
    let origin = i32::from(view.area.x);
    let left = i32::from(p.aether.x) - origin - 1;
    if !p.radar.is_empty() {
        // In the narrowest column the name starts at the edge of the screen, so it ends before the seam.
        scene::bright_logo(&mut sheet, (left - 1 - scene::LOGO_COLS).clamp(0, 1), 3);
        seam(&mut sheet, left, if navigating { tones.accent } else { tones.line });
    }
    if p.quota.height > 1 { seam(&mut sheet, i32::from(p.aether.right()) - origin, tones.line); }
    render_agents(frame, p, view.state, view.content, view.panel);
    render_chat(frame, view);
    let input_box = layout::input_box(p.input);
    let writing = view.state.focus == Focus::Input && view.state.modal.is_none();
    let edge = if writing { theme::mix(tones.bg, tones.accent, 0.7) } else { tones.faint };
    Sheet::new(frame.buffer_mut(), view.area).outline(input_box, edge);
    render_composer(frame, view);
    if input_box.bottom() < view.area.bottom() {
        render_hints(frame, view, Rect::new(input_box.x + 2, input_box.bottom(), input_box.width.saturating_sub(2), 1));
    }
    render_column(frame, view);
}

/// A line between two columns that comes out of the background and goes back into it.
fn seam(sheet: &mut Sheet, x: i32, ink: ratatui::style::Color) {
    let bg = theme::tones().bg;
    let last = sheet.height() - 1;
    for y in 1..last {
        let along = (f64::from(y) / f64::from(last) * std::f64::consts::PI).sin() * 1.6;
        sheet.mark(x, y, "│", theme::mix(bg, ink, along.min(1.0) as f32), false);
    }
}

/// The planet in the right column, measured from the column's corner: its orbit, its own radius and the first row
/// under it.
fn globe(column: Rect) -> (Orbit, f64, i32) {
    let (radius, planet) = if column.width >= BIG.0 && column.height >= BIG.1 { (20.0, 9.7) } else { (13.0, 6.2) };
    (Orbit { cx: f64::from(column.width) / 2.0, cy: radius + 1.4, radius }, planet, radius as i32 + 2)
}

/// The moons: every agent that works, waits, failed or finished, and the one the cursor is on. Each with how far round
/// it is. One that works goes round as its rail moon does (`Content::travel`); a finished one rests where its name
/// puts it.
fn moons<'a>(agents: &'a [Agent<'a>], content: &Content) -> Vec<(&'a Agent<'a>, f64)> {
    agents.iter().filter(|agent| !agent.rests() || agent.selected).map(|agent| {
        let turn = if agent.row.done {
            let sum = agent.row.id.bytes().fold(7_u32, |sum, byte| sum.wrapping_mul(31).wrapping_add(u32::from(byte)));
            f64::from(sum % 1_000) / 1_000.0
        } else {
            content.travel.leg(&agent.row.id).turn(content.phase)
        };
        (agent, planet::angle(turn))
    }).collect()
}

pub(super) fn agents_at(p: &layout::Panels, content: &Content) -> Vec<(Rect, String)> {
    if p.quota.height <= 1 { return Vec::new(); }
    let (orbit, _, _) = globe(p.quota);
    let agents = agents(content);
    let mut out: Vec<(Rect, String)> = moons(&agents, content).into_iter().filter_map(|(agent, angle)| {
        let (x, y) = orbit.cell(angle);
        cells_of(p.quota, x, y, 1, 1).map(|cell| (cell, agent.row.id.clone()))
    }).collect();
    // The last one drawn is the one on top.
    out.reverse();
    out
}

/// The planet with its moons, what the selection is, and the quotas; one line of quotas on a screen with no column.
fn render_column(frame: &mut Frame, view: &View) {
    let (column, content) = (view.p.quota, view.content);
    if column.is_empty() { return; }
    if column.height == 1 {
        frame.render_widget(Paragraph::new(view.quota.rail_line(usize::from(column.width))), column);
        return;
    }
    let tones = theme::tones();
    let (orbit, planet, below) = globe(column);
    let agents = agents(content);
    let mut sheet = Sheet::new(frame.buffer_mut(), column);
    // A live run in course lights the stretch of the orbit of its finished steps (S13).
    let run = view.panel.and_then(|panel| panel.live_test.progress()).filter(|run| run.total > 0).map_or(0.0, |run| run.done as f64 / run.total as f64);
    orbit.draw(&mut sheet, theme::mix(tones.bg, tones.faint, 0.75), run, tones.accent);
    planet::draw(&mut sheet, orbit.cx, orbit.cy, planet, scene::time(content.phase) * 0.06);
    for (agent, angle) in moons(&agents, content) {
        if agent.works() { orbit.trail(&mut sheet, angle, agent.tone(), tones.bg); }
        let (symbol, ink) = match (&agent.telling, agent.selected) {
            (roster::Telling::Alert(..), _) => (if agent.row.state == "error" { "×" } else { "◆" }, agent.said().1),
            (roster::Telling::Done(_), false) => ("●", tones.ok),
            (roster::Telling::Done(_), true) => ("◉", tones.ok),
            (roster::Telling::Resting, _) => ("○", agent.tone()),
            (_, true) => ("◉", agent.tone()),
            (_, false) => ("●", agent.tone()),
        };
        let (x, y) = orbit.cell(angle);
        sheet.mark(x, y, symbol, ink, true);
    }
    let ornaments = universe::ornaments();
    let words = [ornaments.name.then_some("Nikolsita"), ornaments.heart.then_some("♥")].into_iter().flatten().collect::<Vec<_>>().join(" ");
    if !words.is_empty() {
        let width = Span::raw(words.as_str()).width() as i32;
        sheet.text((sheet.width() - width) / 2, below, &words, tones.accent2, true, usize::MAX);
    }
    let first = below + i32::from(!words.is_empty());
    let caption = orbit_caption(content, view.panel, usize::from(column.width).saturating_sub(2 * INSET as usize));
    for (y, line) in (first..below + 2).zip(caption) {
        if let Some(row) = cells_of(column, 0, y, i32::from(column.width), 1) {
            frame.render_widget(Paragraph::new(line).alignment(Alignment::Center), row);
        }
    }
    let used = render_quotas(frame, view, below + 3);
    render_monitor(frame, column, u16::try_from(i32::from(column.height) - used - 1).unwrap_or(0));
}

/// One reading per provider from the row `from` of the column: its tightest window over a bar, or its money. Returns
/// the first row under them.
fn render_quotas(frame: &mut Frame, view: &View, from: i32) -> i32 {
    let tones = theme::tones();
    let gauges = view.quota.gauges();
    let mut sheet = Sheet::new(frame.buffer_mut(), view.p.quota);
    let (right, bottom) = (sheet.width() - INSET, sheet.height());
    let bars = gauges.iter().filter(|gauge| matches!(gauge.said, Said::Left { .. })).count() as i32;
    let others = gauges.len() as i32 - bars;
    // A blank row between two providers where the column has them all to give.
    let step = if from + 3 * bars + others <= bottom { 3 } else { 2 };
    let mut y = from;
    for (n, gauge) in gauges.iter().enumerate() {
        let rows = if matches!(gauge.said, Said::Left { .. }) { 2 } else { 1 };
        let rest = gauges.len() - n;
        if y + rows > bottom || (y + rows == bottom && rest > 1) {
            if y < bottom { sheet.text(INSET, y, &format!("{rest} más con /usage"), tones.mute, false, usize::MAX); }
            return y + 1;
        }
        sheet.mark(INSET, y, theme::identity(gauge.brand).icon, theme::agent_tone(gauge.brand), false);
        let (value, ink) = match &gauge.said {
            Said::Left { left, short, .. } => (format!("{left}%"), left_ink(*short, tones.text)),
            Said::Money(sum) => (sum.clone(), tones.text),
            Said::Nothing => (SIN_LECTURA.to_owned(), tones.mute),
        };
        let start = sheet.right(right, y, &value, ink, gauge.said != Said::Nothing);
        sheet.text(INSET + 2, y, gauge.name, tones.text, false, (start - INSET - 3).max(0) as usize);
        if let Said::Left { left, short, label, reset } = &gauge.said {
            let window = match reset {
                Some(reset) => format!("{label}, {reset}"),
                None => label.clone(),
            };
            let start = sheet.right(right, y + 1, &window, tones.mute, false);
            let bar = (start - INSET - 2).min(sheet.width() - 19);
            if bar > 2 { sheet.bar(INSET, y + 1, bar, f64::from(*left) / 100.0, left_ink(*short, tones.accent), tones.line); }
            y += step;
        } else {
            y += 1;
        }
    }
    y
}
