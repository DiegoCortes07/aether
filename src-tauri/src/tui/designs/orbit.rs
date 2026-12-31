//! Órbita: three columns with two seams between them and no box but the composer's. The rail's own geometry
//! (`layout::rail`), so its columns are resized and folded the same way, with the chat from the second row.
use super::*;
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

/// The planet in the right column, measured from the column's corner.
struct Globe {
    orbit: Orbit,
    /// The planet's own radius, and how far the sky it has by day reaches. In pixels.
    radius: f64,
    sky: f64,
    /// The first row under it.
    below: i32,
}

fn globe(column: Rect) -> Globe {
    let (orbit, radius, sky) = if column.width >= BIG.0 && column.height >= BIG.1 { (20.0, 9.7, 22.0) } else { (13.0, 6.2, 14.6) };
    Globe { orbit: Orbit::centered(column.width, orbit), radius, sky, below: orbit as i32 + 2 }
}

/// Each visible agent has the same fixed position as in the rail. Finished sessions, which have no
/// rail moon, use a stable position derived from their ID.
fn moons<'a>(agents: &'a [Agent<'a>], content: &Content) -> Vec<(&'a Agent<'a>, f64)> {
    agents.iter().filter(|agent| !agent.rests() || agent.selected).map(|agent| {
        let turn = if agent.row.done {
            let sum = agent.row.id.bytes().fold(7_u32, |sum, byte| sum.wrapping_mul(31).wrapping_add(u32::from(byte)));
            f64::from(sum % 1_000) / 1_000.0
        } else {
            content.travel.leg(&agent.row.id).turn()
        };
        (agent, planet::angle(turn))
    }).collect()
}

pub(super) fn agents_at(p: &layout::Panels, content: &Content) -> Vec<(Rect, String)> {
    if p.quota.height <= 1 { return Vec::new(); }
    let orbit = globe(p.quota).orbit;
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
    let Globe { orbit, radius, sky, below } = globe(column);
    let agents = agents(content);
    // The column starts at its seam; its sky goes on to the edge of the screen.
    let open = Rect { width: view.area.right().saturating_sub(column.x), ..column };
    planet::sky(&mut Sheet::new(frame.buffer_mut(), open), orbit.cx, orbit.cy, radius, sky);
    let mut sheet = Sheet::new(frame.buffer_mut(), column);
    planet::draw(&mut sheet, orbit.cx, orbit.cy, radius, 0.0);
    for (agent, angle) in moons(&agents, content) {
        let (symbol, ink) = match (&agent.telling, agent.selected) {
            (roster::Telling::Alert(..), _) => (if agent.row.state == "error" { "×" } else { "◆" }, agent.said().1),
            (roster::Telling::Done(_), false) => ("●", tones.fills.ok),
            (roster::Telling::Done(_), true) => ("◉", tones.fills.ok),
            (roster::Telling::Resting, _) => ("○", agent.tone()),
            (_, true) => ("◉", agent.fill()),
            (_, false) => ("●", agent.fill()),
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
    if let Some(names) = names(column) {
        frame.render_widget(Paragraph::new(quota::fleet::tabs(view.quota.machines.is_some(), usize::from(names.width))), names);
    }
    let used = render_quotas(frame, view, below + 3);
    render_monitor(frame, column, u16::try_from(i32::from(column.height) - used - 1).unwrap_or(0));
}

/// The names of what the corner can show, in the row of air over the quotas.
pub(super) fn names(column: Rect) -> Option<Rect> {
    if column.height <= 1 { return None; }
    cells_of(column, INSET, globe(column).below + 2, i32::from(column.width) - 2 * INSET, 1)
}

/// Every quota window from `from`, using the shared rail layout. If the column cannot show them all, the last visible
/// row says how many remain and where to inspect them.
fn render_quotas(frame: &mut Frame, view: &View, from: i32) -> i32 {
    let column = view.p.quota;
    let inset = (INSET as u16).min(column.width / 2);
    let body = Rect::new(column.x + inset, column.y, column.width.saturating_sub(inset * 2), column.height);
    let available = (i32::from(body.height) - from).max(0) as usize;
    let mut rows = match &view.quota.machines {
        Some(machines) => machines.column(usize::from(body.width), available),
        None => view.quota.orbit_lines(usize::from(body.width)),
    };
    if rows.len() > available { rows.retain(|line| line.width() > 0); }
    let visible = if rows.len() > available { available.saturating_sub(1) } else { rows.len() };
    let overflow = rows.len().saturating_sub(visible);
    for (offset, line) in rows.into_iter().take(visible).enumerate() {
        if let Some(row) = cells_of(body, 0, from + offset as i32, i32::from(body.width), 1) {
            frame.render_widget(Paragraph::new(line), row);
        }
    }
    if overflow > 0 {
        let guidance = format!("+{overflow} {} · /usage", if overflow == 1 { "línea" } else { "líneas" });
        let y = (from + visible as i32).min(i32::from(body.height) - 1);
        if let Some(row) = cells_of(body, 0, y, i32::from(body.width), 1) {
            frame.render_widget(Paragraph::new(Line::styled(guidance, Style::new().fg(theme::MUTED))), row);
        }
    }
    from + visible as i32 + i32::from(overflow > 0)
}
