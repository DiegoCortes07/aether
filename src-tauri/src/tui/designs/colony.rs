//! Colonia: a strip of ground over the chat, at first light. Each agent that works, waits, failed or finished is a dome
//! with its mascot at the door, the ones that rest are the small dark domes at the left, and each quota is a tank: what
//! is left is what one sees in it. Instead of the tanks there can be the person's machines, each one a rack (F8). Under
//! the strip, the chat; and at the foot a band with the composer.
use super::*;
use crate::tui::quota::Said;
use crate::tui::scene::colony::{self, DOME, HUT, TANK_COLS};

/// Rows of the strip, on a screen of these rows or more.
const STRIPS: [(u16, u16); 3] = [(46, 16), (38, 13), (0, 10)];
/// Rows of words under the strip, and the one of the modes.
const WORDS: u16 = 3;
/// Cells at each side of the conversation.
const MARGIN: u16 = 3;
/// The width from which the domes and the tanks are further apart.
const WIDE: u16 = 190;
/// Small domes at the left, at most.
const HUTS: usize = 3;
/// Rows of pixels of a mascot over the ground: its last one is on it. The ground is on an odd one (`colony::ground`), so
/// a mascot starts with a cell.
const MASCOT: i32 = 7;

fn strip(area: Rect) -> u16 {
    if layout::columns::focused() { return 0; }
    STRIPS.iter().find(|(from, _)| area.height >= *from).map_or(10, |(_, rows)| *rows)
}

pub(super) fn panels(area: Rect, chat: bool, input_rows: u16) -> layout::Panels {
    let strip = strip(area);
    let rows = input_rows.clamp(1, layout::INPUT_MAX_ROWS);
    // The band: a row of air or of key hints, the text and its controls.
    let band = rows + 2;
    let top = area.y + if strip == 0 { 1 } else { strip + WORDS };
    let bottom = area.bottom() - band - 1;
    let aether = Rect::new(area.x + MARGIN - 1, top - 1, area.width - 2 * MARGIN + 2, bottom - top + 2);
    layout::Panels {
        hud: Rect::new(area.x, area.y, area.width, 0),
        radar: floating(aether, chat),
        quota: Rect::new(area.x, area.y + strip, if strip == 0 { 0 } else { area.width }, u16::from(strip > 0)),
        detail: layout::sheet(area),
        aether,
        input: Rect::new(area.x + MARGIN + 1, area.bottom() - 1 - rows, area.width - 2 * MARGIN - 2, rows),
    }
}

/// Where the domes and the tanks go: the first dome, the cells between two of them and the ones between two tanks.
fn spacing(area: Rect) -> (i32, i32, i32) {
    if area.width > WIDE { (40, 38, 15) } else { (29, 28, 12) }
}

/// The agents with a dome, as many as leave room for two tanks: the column of the middle of each, and how many have
/// none.
fn domes<'a, 'b>(area: Rect, agents: &'b [Agent<'a>]) -> (Vec<(i32, &'b Agent<'a>)>, usize) {
    let (first, step, tank) = spacing(area);
    let room = ((i32::from(area.width) - 2 * tank - 1 - (DOME + 13) - first) / step + 1).max(1) as usize;
    let busy: Vec<&Agent> = agents.iter().filter(|agent| !agent.rests()).collect();
    let hidden = busy.len().saturating_sub(room);
    (busy.into_iter().take(room).enumerate().map(|(n, agent)| (first + n as i32 * step, agent)).collect(), hidden)
}

/// The small domes: the first agents that rest, the one the cursor is on among them.
fn huts<'a, 'b>(agents: &'b [Agent<'a>]) -> Vec<(i32, &'b Agent<'a>)> {
    let mut resting: Vec<&Agent> = agents.iter().filter(|agent| agent.rests()).collect();
    if let Some(at) = resting.iter().position(|agent| agent.selected).filter(|at| *at >= HUTS) { resting.swap(HUTS - 1, at); }
    resting.into_iter().take(HUTS).enumerate().map(|(n, agent)| (5 + n as i32 * 6, agent)).collect()
}

pub(super) fn agents_at(area: Rect, p: &layout::Panels, content: &Content) -> Vec<(Rect, String)> {
    let strip = i32::from(strip(area));
    if strip == 0 || p.quota.is_empty() { return Vec::new(); }
    let agents = agents(content);
    let ground = colony::ground(strip as u16) / 2;
    let (domes, _) = domes(area, &agents);
    let (_, step, _) = spacing(area);
    // A dome, its mascot and the words under them.
    let domes = domes.into_iter().map(|(cx, agent)| (cells_of(area, cx - DOME - 1, ground - 9, step - 2, strip + 2 - (ground - 9)), agent));
    let huts = huts(&agents).into_iter().map(|(cx, agent)| (cells_of(area, cx - HUT, ground - 2, 2 * HUT + 1, 3), agent));
    domes.chain(huts).filter_map(|(cells, agent)| cells.map(|cells| (cells, agent.row.id.clone()))).collect()
}

pub(super) fn render(frame: &mut Frame, view: &View) {
    let (area, p) = (view.area, view.p);
    let tones = theme::tones();
    if strip(area) > 0 { render_strip(&mut Sheet::new(frame.buffer_mut(), area), view); }
    render_chat(frame, view);
    render_composer(frame, view);
    let input_box = layout::input_box(p.input);
    render_hints(frame, view, Rect::new(p.input.x, input_box.y, p.input.width, 1));
    let band = Rect::new(area.x, input_box.y, area.width, area.bottom().saturating_sub(input_box.y));
    Sheet::new(frame.buffer_mut(), area).ground(band, tones.sunk);
    render_floating(frame, view);
}

fn render_strip(sheet: &mut Sheet, view: &View) {
    let (area, content) = (view.area, view.content);
    let tones = theme::tones();
    let rows = strip(area);
    let ground = colony::ground(rows);
    let navigating = view.state.focus == Focus::Navigation;
    sheet.lay(&colony::backdrop(area.width, rows));
    let high = (ground - 16).clamp(0, 5);
    if tones.day.is_some() {
        scene::bright_logo(sheet, 3, high);
    } else {
        let name = theme::mix(tones.text, tones.accent, 0.2);
        scene::logo(sheet, 3, high, |_| name);
    }

    let agents = agents(content);
    let (domes, hidden) = domes(area, &agents);
    let (_, step, tank_step) = spacing(area);
    let words = i32::from(rows);
    for (cx, agent) in &domes {
        let tone = agent.fill();
        let done = matches!(agent.telling, roster::Telling::Done(_));
        colony::dome(sheet, *cx, ground, DOME, tone, !done);
        // Working state is readable in the row, while the mascot remains anchored to its dome.
        let row = agent.row;
        let portrait = super::super::sprite::portrait(&row.agent, row.source.as_deref(), row.cloud_profile);
        scene::mascot(sheet, cx + DOME, (ground - MASCOT) / 2, portrait.sprite(), done);
        if done { colony::flag(sheet, *cx, ground, tones.fills.ok); }
        let left = cx - DOME - 1;
        let ink = if agent.selected && navigating { tones.accent } else { tones.text };
        sheet.text(left, words, &roster::called(agent.row), ink, true, (step - 2) as usize);
        let (said, colour) = agent.said();
        let from = if let roster::Telling::Mission(stage) = &agent.telling {
            sheet.bar(left, words + 1, 12, stage.share(), tone, tones.line);
            left + 14
        } else { left };
        sheet.text(from, words + 1, &said, colour, false, (step - 2 - (from - left)) as usize);
    }
    for (cx, agent) in huts(&agents) { colony::dome(sheet, cx, ground, HUT, agent.fill(), agent.selected && navigating); }
    let resting = agents.iter().filter(|agent| agent.rests()).count();
    let first = domes.first().map_or(sheet.width() / 2, |(cx, _)| cx - DOME - 1);
    let on = agents.iter().find(|agent| agent.rests() && agent.selected && navigating);
    if let Some(agent) = on {
        sheet.text(3, words, &roster::called(agent.row), tones.accent, true, (first - 5).max(0) as usize);
        sheet.text(3, words + 1, roster::word(agent.row.state), tones.mute, false, (first - 5).max(0) as usize);
    } else {
        render_rest(sheet, view, 3, words, resting, hidden, (first - 5).max(0) as usize);
    }
    render_notice(sheet, content, 3, words + 2, usize::from(area.width) / 2);

    // The tanks from the right edge, as many as the last dome leaves room for: with too many, the emptiest stay.
    let after = domes.last().map_or(first, |(cx, _)| cx + DOME + 13);
    let room = ((sheet.width() - 1 - after) / tank_step).max(0) as usize;
    if let Some(machines) = &view.quota.machines {
        render_racks(sheet, &machines.cards[..room.min(machines.cards.len())], ground, words, tank_step);
        return;
    }
    let mut gauges: Vec<quota::Gauge> = view.quota.gauges().into_iter().filter(|gauge| gauge.said != Said::Nothing).collect();
    while gauges.len() > room {
        let fullest = gauges.iter().enumerate().max_by_key(|(_, gauge)| match gauge.said { Said::Left { left, .. } => u16::from(left), _ => u16::MAX }).map(|(at, _)| at);
        let Some(at) = fullest else { break };
        gauges.remove(at);
    }
    let mut x = sheet.width() - 1 - gauges.len() as i32 * tank_step;
    for gauge in &gauges {
        let cells = (tank_step - 1) as usize;
        match &gauge.said {
            Said::Left { left, short, label, .. } => {
                colony::tank(sheet, x, ground, Some(f64::from(*left) / 100.0), left_fill(*short, tones.fills.accent));
                let at = sheet.text(x, words, &format!("{left}%"), left_ink(*short, tones.text), true, cells);
                sheet.text(at + 1, words, label, tones.mute, false, (x + cells as i32 - at - 1).max(0) as usize);
            }
            Said::Money(sum) => {
                // Money is no share of anything: its icon stands on the ground where a tank would be.
                sheet.mark(x + TANK_COLS / 2, ground / 2 - 1, theme::identity(gauge.brand).icon, theme::agent_tone(gauge.brand), true);
                sheet.text(x, words, sum, tones.text, true, cells);
            }
            Said::Nothing => {}
        }
        sheet.text(x, words + 1, gauge.name, tones.mute, false, cells);
        x += tank_step;
    }
}

/// The machines in the place of the tanks, this PC first: a rack each, with its processor, its memory and its disk as
/// three columns, and under it the share of its processor in use, or its state when it has none, and its name.
fn render_racks(sheet: &mut Sheet, cards: &[Card], ground: i32, words: i32, step: i32) {
    let tones = theme::tones();
    let cells = (step - 1) as usize;
    let mut x = sheet.width() - 1 - cards.len() as i32 * step;
    for card in cards {
        let share = |used: Option<u8>| used.map(|used| (f64::from(used) / 100.0, load_fill(card, used, tones.fills.accent)));
        let part = |part: &Option<quota::fleet::Part>| share(part.as_ref().map(|part| part.used));
        colony::rack(sheet, x, ground, [share(card.cpu), part(&card.memory), part(&card.disk)], card.sign.fill());
        match card.cpu {
            Some(used) => {
                let at = sheet.text(x, words, &format!("{used}%"), load_ink(card, used, tones.text), true, cells);
                sheet.text(at + 1, words, "CPU", tones.mute, false, (x + cells as i32 - at - 1).max(0) as usize);
            }
            None => { sheet.text(x, words, &card.said, tones.mute, false, cells); }
        }
        sheet.text(x, words + 1, &card.name, tones.mute, false, cells);
        x += step;
    }
}
