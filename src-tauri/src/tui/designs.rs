//! The three designs of the visual prototype of 2026-12 (`/interfaz órbita`, `horizonte`, `colonia`): where each one
//! puts the conversation, the agents and the quotas, and what it paints round them. What is inside is what every
//! interface has: the same chat (`chat::render`), the same composer with its controls, the same list of agents with its
//! keys and the same windows over it all. Everything they say is read from the board; nothing of the prototype's
//! made-up afternoon is here.
//!
//! - `orbit`: three columns with no boxes. The agents at the left, the chat, and at the right a planet with a moon for
//!   each agent at work over the subscription plan and every reported quota window.
//! - `horizon`: the chat as wide as the screen, one line over it with the agents and the quotas, and under it the edge
//!   of a world whose sun rises with the plan in course.
//! - `colony`: a strip of ground over the chat, where each agent is a dome with its mascot and each quota a tank.
//!
//! The agents have a column only in Órbita. In the other two, leaving the composer (Esc) opens their list over the
//! chat's right side (`layout::floats`), with the filter, the folds and the keys it has everywhere; the line and the
//! strip say who works meanwhile, and a click on an agent there opens its session (`agents_at`).
//!
//! A design needs room. Under its measures (`drawn`) the board draws «Riel · Órbita», and under that one's the classic
//! interface, so a narrow terminal always has a screen that fits it. The full-screen live run and an attached terminal
//! are the same with every design.
use super::interface::Interface;
use super::quota::fleet::{Card, Load};
use super::scene::{self, Sheet};
use super::*;

mod colony;
mod horizon;
mod orbit;

#[cfg(test)]
mod tests;

/// The fewest rows Horizonte and Colonia are drawn in; Órbita takes the rail's own measures (`layout::rail_fits`).
const HORIZON_ROWS: u16 = 24;
const COLONY_ROWS: u16 = 30;
/// Cells of the list of agents that floats over the chat, its edges included.
const FLOATING: u16 = 40;

/// The design a screen of `area` is drawn with, `None` when another interface is in use or the design has no room.
pub(super) fn drawn(area: Rect) -> Option<Interface> {
    let design = interface::current();
    let fits = match design {
        Interface::Orbit => layout::rail_fits(area),
        Interface::Horizon => area.width >= layout::RAIL_FROM && area.height >= HORIZON_ROWS,
        Interface::Colony => area.width >= layout::RAIL_FROM && area.height >= COLONY_ROWS,
        Interface::Classic | Interface::Rail => false,
    };
    fits.then_some(design)
}

/// The panels of the design in use on `area`. They keep what the rail's mean to every hit-test: `hud` is empty, `aether`
/// and `radar` are one cell larger on each side than what is drawn in them, `input` is the text inside the composer's
/// box and `quota` is higher than a row only where it is a column. `chat` is whether the user writes to AETHER.
pub(super) fn panels(area: Rect, chat: bool, input_rows: u16) -> Option<layout::Panels> {
    match drawn(area)? {
        Interface::Orbit => orbit::panels(area, input_rows),
        Interface::Horizon => Some(horizon::panels(area, chat, input_rows)),
        Interface::Colony => Some(colony::panels(area, chat, input_rows)),
        Interface::Classic | Interface::Rail => None,
    }
}

/// What one frame of a design shows.
pub(super) struct View<'a> {
    pub(super) area: Rect,
    pub(super) p: &'a layout::Panels,
    pub(super) state: &'a State,
    pub(super) content: &'a Content,
    pub(super) panel: Option<&'a Panel>,
    pub(super) quota: &'a Quota,
    pub(super) bar: &'static [shortcuts::Hint],
}

pub(super) fn render(frame: &mut Frame, view: &View) {
    match drawn(view.area) {
        Some(Interface::Orbit) => orbit::render(frame, view),
        Some(Interface::Horizon) => horizon::render(frame, view),
        Some(Interface::Colony) => colony::render(frame, view),
        _ => {}
    }
}

/// Where the design shows an agent outside its list, with the id of its row: the cells it was drawn in.
pub(super) fn agents_at(area: Rect, p: &layout::Panels, content: &Content) -> Vec<(Rect, String)> {
    match drawn(area) {
        Some(Interface::Orbit) => orbit::agents_at(p, content),
        Some(Interface::Horizon) => horizon::agents_at(p, content),
        Some(Interface::Colony) => colony::agents_at(area, p, content),
        _ => Vec::new(),
    }
}

/// The row with the names of what the corner of the quotas can show, in the design that writes them. In the other two
/// the corner is part of a scene, and F8 changes it.
pub(super) fn corner_names(area: Rect, p: &layout::Panels) -> Option<Rect> {
    (drawn(area) == Some(Interface::Orbit)).then(|| orbit::names(p.quota)).flatten()
}

/// One root session as the designs draw it.
struct Agent<'a> {
    row: &'a radar::RadarRow,
    /// The cursor stands on it or on one of its sub-agents.
    selected: bool,
    telling: roster::Telling,
}

impl Agent<'_> {
    /// Its colour in the theme in use, final.
    fn tone(&self) -> ratatui::style::Color {
        theme::agent_tone(self.key())
    }

    /// The same to draw with: its moon, its dome.
    fn fill(&self) -> ratatui::style::Color {
        theme::agent_fill(self.key())
    }

    fn key(&self) -> &str {
        if self.row.source.as_deref() == Some("gentle-shell") { "gentle-shell" } else { &self.row.agent }
    }

    fn icon(&self) -> &'static str {
        theme::identity_of(&self.row.agent, self.row.source.as_deref()).icon
    }

    fn rests(&self) -> bool {
        self.telling == roster::Telling::Resting
    }

    fn works(&self) -> bool {
        matches!(self.telling, roster::Telling::Mission(_) | roster::Telling::Working(_))
    }

    /// What it does in a word or two, and the colour it is said in, final.
    fn said(&self) -> (String, ratatui::style::Color) {
        let tones = theme::tones();
        match &self.telling {
            roster::Telling::Alert(word, _) if self.row.state == "error" => ((*word).to_owned(), tones.err),
            roster::Telling::Alert(word, _) => ((*word).to_owned(), tones.warn),
            roster::Telling::Mission(stage) => (format!("{} de {}", stage.reached, stage.all), tones.accent),
            roster::Telling::Working(what) => (what.clone(), tones.soft),
            roster::Telling::Done(word) => ((*word).to_owned(), tones.ok),
            roster::Telling::Resting => (roster::word(self.row.state).to_owned(), tones.mute),
        }
    }
}

/// Every root session on the board, in its order.
fn agents(content: &Content) -> Vec<Agent<'_>> {
    roster::roots(&content.tree).map(|(row, lines)| Agent {
        row,
        selected: content.selected.is_some_and(|at| lines.contains(&at)),
        telling: roster::telling(row, roster::stage_of(&content.stages, &row.id)),
    }).collect()
}

/// The cells of a sheet over `area`, as cells of the frame; `None` for what falls out of it.
fn cells_of(area: Rect, x: i32, y: i32, width: i32, height: i32) -> Option<Rect> {
    let (left, top) = (x.max(0), y.max(0));
    let (right, bottom) = ((x + width).min(i32::from(area.width)), (y + height).min(i32::from(area.height)));
    (left < right && top < bottom).then(|| Rect::new(area.x + left as u16, area.y + top as u16, (right - left) as u16, (bottom - top) as u16))
}

/// The inside of the chat, given one cell larger on every side (`panels`).
fn chat_inside(p: &layout::Panels) -> Rect {
    theme::block(AETHER_TITLE).inner(p.aether)
}

/// The list of agents over the right side of the chat `aether`, where the design has no column for it: only while the
/// keys move in it, and never in concentration. It leaves the row of the answer's actions, the last one, free.
fn floating(aether: Rect, chat: bool) -> Rect {
    if chat || layout::columns::focused() { return Rect::new(aether.x, aether.y, 0, 0); }
    let width = FLOATING.min(aether.width);
    Rect::new(aether.right() - width, aether.y, width, aether.height.saturating_sub(1))
}

/// The list of agents that floats over the chat, on a plate of its own.
fn render_floating(frame: &mut Frame, view: &View) {
    let radar = view.p.radar;
    if radar.is_empty() { return; }
    frame.render_widget(ratatui::widgets::Clear, radar);
    let block = Block::bordered().border_type(ratatui::widgets::BorderType::Rounded)
        .border_style(Style::new().fg(theme::CYAN)).style(Style::new().fg(theme::TEXT).bg(universe::NIGHT));
    frame.render_widget(block, radar);
    render_agents(frame, view.p, view.state, view.content, view.panel);
}

/// The conversation.
fn render_chat(frame: &mut Frame, view: &View) {
    if let Some(panel) = view.panel { chat::render(frame, chat_inside(view.p), panel); }
    render_modes(frame, Rect { height: 1, ..view.p.aether }, view.panel);
}

/// The words the user writes and, on the row under them, what goes with the message and what answers it. On the bare
/// night: a design that paints there lays its picture under them afterwards (`Sheet::under`, `Sheet::ground`).
fn render_composer(frame: &mut Frame, view: &View) {
    let (state, panel) = (view.state, view.panel);
    render_input(frame, state, view.p.input, &[], panel.and_then(Panel::find_status), panel.and_then(Panel::ghost), universe::NIGHT);
    if let Some(panel) = panel.filter(|_| state.modal.is_none() && state.secret.is_none() && !state.command_mode
        && state.search_view().is_none() && state.find_query().is_none()) {
        composer_controls::draw(frame, layout::input_box(view.p.input), panel);
    }
}

/// The key hints in the row `row`: not while the user simply writes, which needs none, but always the key that stops the
/// use of the computer.
fn render_hints(frame: &mut Frame, view: &View, row: Rect) {
    let writing = view.bar == shortcuts::BAR_ENTRADA;
    let bar: &'static [shortcuts::Hint] = match (writing, layout::columns::focused()) {
        (true, true) => shortcuts::BAR_CONCENTRACION,
        (true, false) => &[],
        (false, _) => view.bar,
    };
    render_key_hints(frame, row, view.panel, bar);
}

/// What the board has to say of the whole list where the list is not on screen: that its data are not complete, or the
/// filter in force. In the row `y` of `sheet`, from the column `x`.
fn render_notice(sheet: &mut Sheet, content: &Content, x: i32, y: i32, room: usize) {
    let tones = theme::tones();
    if let Some(header) = &content.header {
        sheet.text(x, y, header, tones.warn, true, room);
    } else if let Some(filter) = &content.filter {
        let words = format!("{FILTER_WORD} «{}» · {} de {}", radar::clean(&filter.query, 24), filter.shown, filter.total);
        sheet.text(x, y, &words, tones.accent, true, room);
    }
}

/// How many agents rest, and the live run in course: what follows the ones that work. Returns the column after it.
fn render_rest(sheet: &mut Sheet, view: &View, x: i32, y: i32, resting: usize, hidden: usize, room: usize) -> i32 {
    let tones = theme::tones();
    let mut said = Vec::new();
    if hidden > 0 { said.push(format!("{hidden} más")); }
    if resting > 0 { said.push(format!("{resting} en reposo")); }
    if !view.content.observed { said.push(SIN_LECTURA.to_owned()); }
    let at = sheet.text(x, y, &said.join(" · "), tones.soft, false, room);
    let Some(progress) = view.panel.and_then(|panel| panel.live_test.progress()) else { return at };
    let from = if said.is_empty() { at } else { at + 3 };
    let run = format!("▷ pruebas {}/{}", (progress.done + 1).min(progress.total), progress.total);
    sheet.text(from, y, &run, tones.accent, true, room.saturating_sub((from - x).max(0) as usize))
}

/// The colour what is left of a quota is written in: `calm` while it will last.
fn left_ink(short: quota::Short, calm: ratatui::style::Color) -> ratatui::style::Color {
    let tones = theme::tones();
    left_in(short, [calm, tones.warn, tones.err])
}

/// The colour its bar or its tank is drawn in.
fn left_fill(short: quota::Short, calm: ratatui::style::Color) -> ratatui::style::Color {
    let fills = &theme::tones().fills;
    left_in(short, [calm, fills.warn, fills.err])
}

/// The same two for what a machine has in use, which is worse the more there is: `ink` for a number, `fill` for a bar.
/// An old measurement is only `past`.
fn load_ink(card: &Card, used: u8, calm: ratatui::style::Color) -> ratatui::style::Color {
    let tones = theme::tones();
    load_in(card, used, [calm, tones.warn, tones.err], tones.mute)
}

fn load_fill(card: &Card, used: u8, calm: ratatui::style::Color) -> ratatui::style::Color {
    let tones = theme::tones();
    load_in(card, used, [calm, tones.fills.warn, tones.fills.err], tones.mute)
}

fn load_in(card: &Card, used: u8, [calm, high, full]: [ratatui::style::Color; 3], past: ratatui::style::Color) -> ratatui::style::Color {
    match quota::fleet::load(used) {
        _ if !card.live => past,
        Load::Calm => calm,
        Load::High => high,
        Load::Full => full,
    }
}

fn left_in(short: quota::Short, [calm, low, critical]: [ratatui::style::Color; 3]) -> ratatui::style::Color {
    match short {
        quota::Short::Enough => calm,
        quota::Short::Low => low,
        quota::Short::Critical => critical,
    }
}
