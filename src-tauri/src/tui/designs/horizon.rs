//! Horizonte: the chat across the whole screen between one line of agents and quotas and the edge of a world. The
//! light says how AETHER is: strong while it works, with the sun further along the edge at every step of its plan that
//! is behind; low before it starts, while it asks who should do something; and calm at rest. Each agent at work is a
//! light over the edge. The line can show the person's machines instead of the quotas (F8).
use super::*;
use crate::tui::quota::Said;
use crate::tui::scene::horizon::Horizon;

/// Rows of light between the conversation and the composer, on a screen of these rows or more.
const BANDS: [(u16, u16); 3] = [(46, 7), (34, 5), (0, 3)];
/// Rows the composer's text ends over the bottom of the screen: its controls, the key hints and a row of air.
const FOOT: u16 = 3;
/// Rows of the conversation the glow already reaches, faint.
const REACH: i32 = 9;
/// Cells the words of the conversation are indented in it (`chat`): its margin and the prompt or the mark before them.
const HANG: u16 = 3;
/// How much lower the edge is at the sides of the screen than at its middle, in pixels.
const SAG: f64 = 7.0;
/// The share of the line over the chat the agents have; the quotas have the rest.
const AGENTS: i32 = 60;
/// The width from which the line has whole names and bars.
const WIDE: i32 = 190;

fn margin(area: Rect) -> u16 {
    ((f64::from(area.width) * 0.035).round() as u16).max(5)
}

fn band(area: Rect) -> u16 {
    BANDS.iter().find(|(from, _)| area.height >= *from).map_or(3, |(_, rows)| *rows)
}

/// The row the composer's text is on while it is one row: the light is drawn from it, so it does not move with a draft.
fn prompt_row(area: Rect) -> u16 {
    area.height - FOOT - 1
}

pub(super) fn panels(area: Rect, chat: bool, input_rows: u16) -> layout::Panels {
    let alone = layout::columns::focused();
    let (margin, band) = (margin(area), band(area));
    let rows = input_rows.clamp(1, layout::INPUT_MAX_ROWS);
    let input_y = area.y + area.height - FOOT - rows;
    // The line, a row of air and the one of the modes; a low screen has no air to give.
    let top = area.y + if alone { 1 } else if area.height >= BANDS[1].0 { 4 } else { 3 };
    // A longer draft takes the rows of the light first, then the conversation's.
    // `aether` ends one cell lower than what is drawn in it, and the composer's box starts one row over its text.
    let bottom = (area.y + prompt_row(area) - band).min(input_y - 2);
    // The user's prompt hangs out of the margin, here and in the composer, so all the words start at the same column.
    let aether = Rect::new(area.x + margin - HANG - 1, top - 1, area.width - 2 * margin + HANG + 2, bottom - top + 2);
    layout::Panels {
        hud: Rect::new(area.x, area.y, area.width, 0),
        radar: floating(aether, chat),
        quota: if alone { Rect::new(area.x, area.y, 0, 0) } else { Rect::new(area.x + margin, area.y + 1, area.width - 2 * margin, 1) },
        detail: layout::sheet(area),
        aether,
        input: Rect::new(area.x + margin - 2, input_y, area.width - 2 * margin + 2, rows),
    }
}

/// The world of this frame.
fn world(view: &View, seconds: f64) -> Horizon {
    let area = view.area;
    let busy = view.panel.is_some_and(Panel::busy);
    let asks = view.panel.is_some_and(Panel::asking);
    let (sun, power) = if asks {
        (0.12, 0.72)
    } else if busy {
        let (gone, all) = view.panel.and_then(Panel::plan_steps).unwrap_or((0, 1));
        let way = gone.min(all) as f64 / all.max(1) as f64;
        (0.2 + 0.5 * way + (seconds * 0.004) % 0.1, 1.12 + (seconds * 0.9).sin() * 0.04)
    } else {
        (0.74, 0.92)
    };
    let prompt = i32::from(prompt_row(area));
    let band = i32::from(band(area));
    Horizon {
        width: area.width,
        height: area.height,
        from: (prompt - band - 1 - REACH) * 2,
        peak: (prompt - (band + 1) / 2) * 2,
        sag: SAG,
        sun,
        power,
    }
}

pub(super) fn render(frame: &mut Frame, view: &View) {
    let (area, p) = (view.area, view.p);
    let alone = layout::columns::focused();
    let seconds = scene::time(view.content.phase);
    render_chat(frame, view);
    render_composer(frame, view);
    let input_box = layout::input_box(p.input);
    render_hints(frame, view, Rect::new(input_box.x + 2, input_box.bottom(), input_box.width.saturating_sub(4), 1));
    // The light goes under all of it: the words of the conversation and of the composer are printed on it.
    let world = world(view, seconds);
    let mut sheet = Sheet::new(frame.buffer_mut(), area);
    sheet.under(&world.picture());
    let last = i32::from(p.aether.bottom()) - i32::from(area.y) - 1;
    let first = if alone { 0 } else { 2 };
    sheet.stars(first..last, 46.0, seconds);
    let agents = agents(view.content);
    // At least one row is free between the last of the conversation and the box of the composer (`panels`): a light stays
    // in there where the edge goes behind the words of either.
    let (highest, lowest) = (last, i32::from(input_box.y) - i32::from(area.y) - 1);
    for (agent, (x, y)) in lights(&agents, &world) {
        let y = y.clamp(highest, lowest.max(highest));
        sheet.mark(x, y, if agent.selected { "◉" } else { "●" }, agent.fill(), true);
    }
    if !alone {
        render_line(&mut sheet, view, &agents);
        let left = i32::from(p.quota.x - area.x);
        render_notice(&mut sheet, view.content, left, 2, usize::from(p.quota.width) / 2);
    }
    render_floating(frame, view);
}

/// The agents at work as stationary lights along the edge, in cells of the screen.
fn lights<'a>(agents: &'a [Agent<'a>], world: &Horizon) -> Vec<(&'a Agent<'a>, (i32, i32))> {
    let width = f64::from(world.width);
    agents.iter().filter(|agent| agent.works()).take(6).enumerate().map(|(n, agent)| {
        let x = width * (0.16 + n as f64 * 0.13);
        (agent, (x.floor() as i32, (world.limb(x) / 2.0).floor() as i32 - 2))
    }).collect()
}

/// One agent on the line over the chat: its icon at `x`, its name and what it does.
struct Tag<'a, 'b> {
    agent: &'b Agent<'a>,
    x: i32,
    name: String,
    said: (String, ratatui::style::Color),
}

impl Tag<'_, '_> {
    fn width(&self) -> i32 {
        3 + (Span::raw(self.name.as_str()).width() + Span::raw(self.said.0.as_str()).width()) as i32
    }
}

/// The agents that are not resting, from the column `from` of a line `width` cells wide, as many as fit in the agents'
/// share of it; how many are left out, and the column after the last one.
fn tags<'a, 'b>(agents: &'b [Agent<'a>], from: i32, width: i32) -> (Vec<Tag<'a, 'b>>, usize, i32) {
    let end = width * AGENTS / 100;
    let mut out: Vec<Tag> = Vec::new();
    let mut x = from;
    let busy: Vec<&Agent> = agents.iter().filter(|agent| !agent.rests()).collect();
    for &agent in &busy {
        let name = commands::clip(&roster::called(agent.row), if width >= WIDE { 28 } else { 14 });
        // What a session with no mission does takes one word here: the tool it runs is in its card.
        let (said, ink) = agent.said();
        let said = said.split(" · ").next().unwrap_or_default().to_owned();
        let tag = Tag { agent, x, name, said: (said, ink) };
        // The count of the rest keeps its cells.
        if tag.x + tag.width() > end - 16 { break; }
        x += tag.width() + 3;
        out.push(tag);
    }
    let hidden = busy.len() - out.len();
    (out, hidden, x)
}

/// Cells of the name at the start of the line, with its air.
const NAME: i32 = 10;

/// The machines in the place of the quotas, from the right edge inwards while they fit between the columns `from` and
/// `right`: the mark of the state of each one, its name and how much of its processor and its memory is in use.
fn render_machines(sheet: &mut Sheet, cards: &[Card], y: i32, (from, mut right): (i32, i32), wide: bool, calm: ratatui::style::Color) {
    let tones = theme::tones();
    let bar = if wide { 6 } else { 0 };
    for card in cards.iter().rev() {
        let name = commands::clip(&card.name, if wide { 20 } else { 12 });
        let loads: Vec<(&str, u8)> = [("CPU", card.cpu), ("RAM", card.memory.as_ref().map(|part| part.used))].into_iter()
            .filter_map(|(label, used)| Some((label, used?))).collect();
        // Two cells of air, the label and one more, and the bar with the cell after it.
        let each = |used: u8| 6 + Span::raw(format!("{used}%")).width() as i32 + if wide { bar + 1 } else { 0 };
        let said = if loads.is_empty() { 1 + Span::raw(card.said.as_str()).width() as i32 } else { loads.iter().map(|(_, used)| each(*used)).sum() };
        let cells = 2 + Span::raw(name.as_str()).width() as i32 + said;
        if right - cells < from { break; }
        let at = right - cells;
        sheet.mark(at, y, card.sign.mark(), card.sign.fill(), true);
        let mut at = sheet.text(at + 2, y, &name, tones.soft, false, usize::MAX);
        if loads.is_empty() { sheet.text(at + 1, y, &card.said, tones.mute, false, usize::MAX); }
        for (label, used) in loads {
            at = sheet.text(at + 2, y, label, tones.mute, false, usize::MAX) + 1;
            if wide {
                sheet.bar(at, y, bar, f64::from(used) / 100.0, load_fill(card, used, calm), tones.line);
                at += bar + 1;
            }
            let warned = card.live && quota::fleet::load(used) != Load::Calm;
            at = sheet.text(at, y, &format!("{used}%"), load_ink(card, used, tones.soft), warned, usize::MAX);
        }
        right -= cells + 4;
    }
}

fn render_line(sheet: &mut Sheet, view: &View, agents: &[Agent]) {
    let tones = theme::tones();
    let line = view.p.quota;
    let (left, width) = (i32::from(line.x - view.area.x), i32::from(line.width));
    let y = i32::from(line.y - view.area.y);
    sheet.text(left, y, "aether", tones.accent, true, usize::MAX);
    let (tags, hidden, after) = tags(agents, NAME, width);
    for tag in &tags {
        let ink = if tag.agent.selected && view.state.focus == Focus::Navigation { tones.accent } else { tones.text };
        sheet.mark(left + tag.x, y, tag.agent.icon(), tag.agent.tone(), false);
        let at = sheet.text(left + tag.x + 2, y, &tag.name, ink, tag.agent.selected, usize::MAX);
        sheet.text(at + 1, y, &tag.said.0, tag.said.1, false, usize::MAX);
    }
    let resting = agents.iter().filter(|agent| agent.rests()).count();
    let room = (width * AGENTS / 100 - after).max(0) as usize;
    let agents_end = render_rest(sheet, view, left + after, y, resting, hidden, room);

    // The quotas from the right edge inwards, in their order: what is left of the tightest window of each.
    let calm = if tones.day.is_some() { tones.fills.accent } else { tones.soft };
    let mut right = left + width;
    if let Some(machines) = &view.quota.machines {
        render_machines(sheet, &machines.cards, y, (agents_end + 3, right), width >= WIDE, calm);
        return;
    }
    for gauge in view.quota.gauges().iter().rev() {
        let (value, ink, bar) = match &gauge.said {
            Said::Left { left, short, .. } => (format!("{left}%"), left_ink(*short, tones.soft), Some((f64::from(*left) / 100.0, *short))),
            Said::Money(sum) => (sum.clone(), tones.soft, None),
            Said::Nothing => continue,
        };
        let bar = bar.filter(|_| width >= WIDE);
        let cells = Span::raw(value.as_str()).width() as i32 + 2 + if bar.is_some() { 9 } else { 0 };
        if right - cells < agents_end + 3 { break; }
        let warned = matches!(&gauge.said, Said::Left { short, .. } if *short != quota::Short::Enough);
        let mut at = sheet.right(right, y, &value, ink, warned) - 1;
        if let Some((share, short)) = bar {
            at -= 8;
            sheet.bar(at, y, 8, share, left_fill(short, calm), tones.line);
            at -= 1;
        }
        sheet.mark(at - 1, y, theme::identity(gauge.brand).icon, theme::agent_tone(gauge.brand), false);
        right = at - 4;
    }
}

pub(super) fn agents_at(p: &layout::Panels, content: &Content) -> Vec<(Rect, String)> {
    if p.quota.is_empty() { return Vec::new(); }
    let agents = agents(content);
    let (tags, _, _) = tags(&agents, NAME, i32::from(p.quota.width));
    tags.iter().filter_map(|tag| cells_of(p.quota, tag.x, 0, tag.width(), 1).map(|cells| (cells, tag.agent.row.id.clone()))).collect()
}
