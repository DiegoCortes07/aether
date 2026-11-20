//! The `/model` picker (T8d, T9; S10, S17): two modal steps drawn by one `Picker`. Step 1 lists the engines the assistant knows
//! (`assistant::engine::capabilities`, the one fixed table the desktop also serves) and moves a cursor over them; Enter on one that has
//! models closes it and opens step 2, which lists EVERY model of that engine (`assistant::models`, a static table: opening the picker
//! spawns no CLI). The picker never saves anything itself: the loop applies the choice through `Panel` and closes it.
//! A third mode (T6, S6) is the effort modal of a bare `/effort`: the same step machinery, frame and window over the levels of one model
//! (`Picker::for_efforts`), with its own title and keys; Esc closes it (there is no step 1 to go back to).
//!
//! The terminal has no providers and no Memory, so two facts are deliberately unknown here: DeepSeek's readiness
//! (read as «Disponibilidad no comprobada.», never «Sin clave.») and the current selection (fixed copy, no «(actual)»).
//! With a chat the rows come from the passive probe (`assistant::availability`): opening the modal only stats files.

use super::keys::Dir;
use super::theme;
use crate::assistant::engine::{capabilities, EngineCapability};
use super::tree::CURSOR;
use crate::assistant::models;
use ratatui::buffer::Buffer;
use std::{borrow::Cow, cell::Cell};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use ratatui::Frame;

#[cfg(test)]
mod tests;

pub(super) const SELECTION_UNKNOWN: &str = "Selección actual: no disponible en la terminal";
pub(super) const CHOOSE_LATER: &str = "Enter elige · /provider <motor>";
pub(super) const TITLE: &str = "Proveedor";
/// The keys of step 2, in its bottom border.
pub(super) const MODELS_HINT: &str = "Enter guarda · Esc vuelve";
/// The keys of the effort modal, in its bottom border: Esc closes it (there is no step to go back to).
pub(super) const EFFORT_HINT: &str = "Enter guarda · Esc cierra";
/// The last row of the effort modal: forget the saved level (`/effort default`).
const DEFAULT_ROW: &str = "default";
const AVAILABLE: &str = "Disponible";
const UNAVAILABLE: &str = "No disponible";
const UNCHECKED: &str = "Disponibilidad no comprobada.";
/// The modal never grows wider than this (cells, borders included); a row carries the provider's passive reason (CLI missing, no session).
const MAX_WIDTH: u16 = 92;
/// The width of the modal when its rows are short (the unchecked picker).
const BASE_WIDTH: u16 = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) label: &'static str,
    pub(super) word: String,
}

/// One model of step 2.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ModelRow {
    name: Cow<'static, str>,
    display: Cow<'static, str>,
    /// The first model of the table: what the provider uses when none is saved.
    default: bool,
}

/// Step 2: the models of one engine, its saved model (the «(actual)» one) and where the cursor and the visible window are.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ModelStep {
    engine: &'static str,
    rows: Vec<ModelRow>,
    saved: Option<String>,
    cursor: usize,
    /// First row drawn. Moved by the draw (which knows how many rows fit) so the cursor stays visible, and read by the click
    /// mapping: it is what the last frame showed.
    top: Cell<usize>,
    /// `Some` when this step is the effort modal (T6): its title. The rows are then the levels of one model (`name` is the level,
    /// or `default`), not models: the same frame, window, cursor and click mapping, with its own title, keys and row text.
    effort: Option<String>,
    launch: Option<(String, String)>,
}

/// What the modal shows and where its cursor is. `chose` only makes the fixed footer appear.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Picker {
    rows: Vec<Row>,
    /// The saved engine when the caller knows it; the terminal never does.
    current: Option<String>,
    /// The cursor of step 1; step 2 leaves it where it was, so going back lands on the provider that was opened.
    pub(super) cursor: usize,
    pub(super) chose: bool,
    /// What the last Enter answered (the panel's note), drawn inside the modal so it is seen in the same redraw.
    notice: Option<String>,
    /// `Some` while step 2 is open.
    models: Option<ModelStep>,
}

impl Default for Picker {
    /// The terminal's picker: readiness unchecked, selection unknown.
    fn default() -> Self {
        Self::new(&capabilities(None), None)
    }
}

impl Picker {
    pub(super) fn new(caps: &[EngineCapability], current: Option<&str>) -> Self {
        Self { rows: caps.iter().map(row).collect(), current: current.map(str::to_owned), cursor: 0, chose: false, notice: None, models: None }
    }

    /// The engines of step 1.
    #[cfg(test)]
    pub(super) fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The effort modal (T6, S6): the levels of one model as rows, in the order given, with the cursor on `current` (else on `default`,
    /// else on the first row). Unless the level is part of the model id (AGY), a last `default` row hands the choice back to the model's
    /// default. `None` without levels: there is nothing to pick. The cursor and the marks only read what the caller passes: this
    /// modal never saves anything itself, the loop applies the row through the panel's `/effort` path.
    pub(super) fn for_efforts(engine: &'static str, title: String, levels: &[&'static str], default: Option<&str>, current: Option<&str>) -> Option<Self> {
        if levels.is_empty() {
            return None;
        }
        let in_model = models::effort_is_in_model(engine);
        let default = default.filter(|_| !in_model);
        let mut rows: Vec<ModelRow> = levels.iter().map(|l| ModelRow { name: (*l).into(), display: (*l).into(), default: default == Some(*l) }).collect();
        if !in_model {
            rows.push(ModelRow { name: DEFAULT_ROW.into(), display: DEFAULT_ROW.into(), default: false });
        }
        let saved = current.filter(|c| levels.contains(c)).map(str::to_owned);
        let cursor = saved.as_deref().or(default).and_then(|l| rows.iter().position(|r| r.name == l)).unwrap_or(0);
        let step = ModelStep { engine, rows, saved, cursor, top: Cell::new(0), effort: Some(title), launch: None };
        Some(Self { rows: Vec::new(), current: None, cursor: 0, chose: false, notice: None, models: Some(step) })
    }

    pub(super) fn for_launch(view: crate::aether::LaunchSelection) -> Self {
        let label = crate::assistant::actions::launch::label(&view.program);
        let engine = crate::assistant::actions::launch::engine_for(&view.program).unwrap_or("gentle-shell");
        let rows: Vec<_> = view.models.into_iter().map(|id| ModelRow { display: id.clone().into(), name: id.into(), default: false }).collect();
        let cursor = view.preferred.as_deref().and_then(|p| rows.iter().position(|r| r.name == p)).unwrap_or(0);
        let notice = if !view.catalog_available {
            Some("Catálogo no disponible para este agente.".into())
        } else {
            rows.is_empty().then(|| "No hay modelos disponibles para este agente.".into())
        };
        let step = ModelStep { engine, rows, saved: view.preferred, cursor, top: Cell::new(0), effort: None,
            launch: Some((view.id, format!("Modelo de inicio · {label}"))) };
        Self { rows: Vec::new(), current: None, cursor: 0, chose: false, notice, models: Some(step) }
    }

    pub(super) fn launch_id(&self) -> Option<&str> {
        Some(&self.models.as_ref()?.launch.as_ref()?.0)
    }

    pub(super) fn launch_model(&self) -> Option<&str> {
        let step = self.models.as_ref().filter(|m| m.launch.is_some())?;
        Some(step.rows.get(step.cursor)?.name.as_ref())
    }

    /// Rows of the step that is open.
    pub(super) fn len(&self) -> usize {
        self.models.as_ref().map_or(self.rows.len(), |m| m.rows.len())
    }

    /// Back to the first engine with no footer (the tests open a modal this way; the loop rebuilds the picker instead).
    #[cfg(test)]
    pub(super) fn reset(&mut self) {
        self.cursor = 0;
        self.chose = false;
        self.notice = None;
        self.models = None;
    }

    /// The engine under the cursor of step 1.
    pub(super) fn cursor_label(&self) -> Option<&'static str> {
        self.rows.get(self.cursor).map(|r| r.label)
    }

    /// Whether step 2 of the `/model` picker is open (the effort modal is not a step: Esc closes it).
    pub(super) fn in_models(&self) -> bool {
        self.models.as_ref().is_some_and(|m| m.effort.is_none() && m.launch.is_none())
    }

    /// The engine and the model under the cursor of step 2.
    pub(super) fn cursor_model(&self) -> Option<(&'static str, &str)> {
        let step = self.models.as_ref().filter(|m| m.effort.is_none() && m.launch.is_none())?;
        step.rows.get(step.cursor).map(|m| (step.engine, m.name.as_ref()))
    }

    /// The level under the cursor of the effort modal (`default` for its last row); `None` in any other picker.
    pub(super) fn cursor_effort(&self) -> Option<&str> {
        let step = self.models.as_ref().filter(|m| m.effort.is_some())?;
        step.rows.get(step.cursor).map(|m| m.name.as_ref())
    }

    /// Closes step 1 and opens step 2 for `engine`: every model of its table, the cursor on `saved` (else on the default).
    /// False, and nothing changes, for an engine without models (`auto`).
    pub(super) fn open_models(&mut self, engine: &'static str, saved: Option<&str>) -> bool {
        let rows: Vec<ModelRow> = models::models_for(engine).iter().enumerate().map(|(i, m)| ModelRow { name: m.name.into(), display: m.display.into(), default: i == 0 }).collect();
        if rows.is_empty() {
            return false;
        }
        let saved = saved.filter(|s| rows.iter().any(|r| r.name == *s)).map(str::to_owned);
        let cursor = saved.as_deref().and_then(|s| rows.iter().position(|r| r.name == s)).unwrap_or(0);
        self.models = Some(ModelStep { engine, rows, saved, cursor, top: Cell::new(0), effort: None, launch: None });
        self.chose = false;
        self.notice = None;
        true
    }

    /// Esc in step 2: back to step 1 (cursor on the provider that was opened, nothing saved). False in step 1: the caller closes.
    pub(super) fn back(&mut self) -> bool {
        if self.models.as_ref().is_some_and(|m| m.effort.is_some() || m.launch.is_some()) {
            return false;
        }
        let was = self.models.take().is_some();
        if was {
            self.chose = false;
            self.notice = None;
        }
        was
    }

    /// Rebuilds the rows and the saved engine from `caps`/`saved`, keeping the cursor, the footer and the notice.
    pub(super) fn refresh(&mut self, caps: &[EngineCapability], saved: &str) {
        self.rows = caps.iter().map(row).collect();
        self.current = Some(saved.to_owned());
        self.cursor = self.cursor.min(self.rows.len().saturating_sub(1));
    }

    /// Enter on a row that was applied or refused: the footer and what the panel answered.
    pub(super) fn answered(&mut self, note: Option<&str>) {
        self.chose = true;
        self.notice = note.map(str::to_owned);
    }

    /// Moves the cursor of the open step one row; it clamps at both ends.
    pub(super) fn step(&mut self, dir: Dir) {
        let (cursor, len) = match self.models.as_mut() {
            Some(m) => (&mut m.cursor, m.rows.len()),
            None => (&mut self.cursor, self.rows.len()),
        };
        *cursor = match dir {
            Dir::Up => cursor.saturating_sub(1),
            Dir::Down => (*cursor + 1).min(len.saturating_sub(1)),
        };
    }

    /// Moves the cursor of the open step to row `i` (a click); true when it moved. An index past the last row changes nothing.
    pub(super) fn pick(&mut self, i: usize) -> bool {
        let len = self.len();
        let cursor = match self.models.as_mut() {
            Some(m) => &mut m.cursor,
            None => &mut self.cursor,
        };
        let moved = i < len && i != *cursor;
        if moved {
            *cursor = i;
        }
        moved
    }

    /// Enter without a chat to apply it: only shows the footer. Nothing is chosen or saved.
    pub(super) fn choose(&mut self) {
        self.chose = true;
    }

    fn notice_lines(&self, width: usize) -> Vec<String> {
        self.notice.as_deref().map(|n| wrap(n, width)).unwrap_or_default()
    }

    fn selection(&self) -> String {
        match &self.current {
            Some(c) => format!("Selección actual: {c}"),
            None => SELECTION_UNKNOWN.to_owned(),
        }
    }

    /// Lines of text under the rows: step 1 has the selection copy and the notice, step 2 only the notice.
    fn extra_lines(&self, inner: usize) -> usize {
        let selection = if self.models.is_some() { 0 } else { wrap(&self.selection(), inner).len() };
        selection + self.notice_lines(inner).len()
    }

    /// One text line per row of the open step. Step 1: gutter, label, «(actual)» only for a known selection, availability.
    /// Step 2: gutter, display name, id, «(predeterminado)» on the default, «(actual)» on the saved model.
    pub(super) fn row_text(&self, i: usize) -> String {
        if let Some(step) = &self.models {
            let m = &step.rows[i];
            let gutter = if i == step.cursor { CURSOR } else { "  " };
            let default = if m.default { " (predeterminado)" } else { "" };
            if step.launch.is_some() {
                let mark = if step.saved.as_deref() == Some(m.name.as_ref()) { " (solicitado)" } else { "" };
                return format!("{gutter}{}{mark}", m.display);
            }
            let mark = if step.saved.as_deref() == Some(m.name.as_ref()) { " (actual)" } else { "" };
            if step.effort.is_some() {
                let about = if m.name == DEFAULT_ROW { " (vuelve al predeterminado del modelo)" } else { "" };
                return format!("{gutter}{}{about}{default}{mark}", m.display);
            }
            return format!("{gutter}{} · {}{default}{mark}", m.display, m.name);
        }
        let r = &self.rows[i];
        let gutter = if i == self.cursor { CURSOR } else { "  " };
        let mark = if self.current.as_deref() == Some(r.label) { " (actual)" } else { "" };
        let transport = match r.label {
            "claude" | "openai" => "sesión CLI · ",
            "anthropic-api" | "openai-api" => "cobro por clave API · ",
            _ => "",
        };
        format!("{gutter}{}{mark}: {transport}{}", r.label, r.word)
    }
}

fn row(c: &EngineCapability) -> Row {
    let word = if c.supported && c.ready == Some(true) {
        AVAILABLE.to_owned()
    } else if let Some(reason) = c.reason {
        reason.to_owned()
    } else if c.supported {
        UNCHECKED.to_owned()
    } else {
        UNAVAILABLE.to_owned()
    };
    Row { label: c.engine, word }
}

/// `text` cut to `width` characters, ending in «…» when something was dropped.
fn clip(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_owned();
    }
    let keep = width.saturating_sub(1);
    text.chars().take(keep).chain(std::iter::once('…').filter(|_| width > 0)).collect()
}

/// Greedy word wrap to `width` characters per line; a word longer than a line is split.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let mut word: Vec<char> = word.chars().collect();
        while word.len() > width {
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            lines.push(word.drain(..width).collect());
        }
        let word: String = word.into_iter().collect();
        if word.is_empty() {
            continue;
        }
        let needed = if line.is_empty() { word.chars().count() } else { line.chars().count() + 1 + word.chars().count() };
        if needed > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Where the modal sits inside `body`: centred, `BASE_WIDTH` wide (up to `MAX_WIDTH` when a row needs it and the two shadow columns still fit), and as tall as its text needs (never taller than `body`).
pub(super) fn modal_area(body: Rect, picker: &Picker) -> Rect {
    let longest = (0..picker.len()).map(|i| picker.row_text(i).chars().count() + 2).max().unwrap_or(0);
    // The border text of step 2 (hint and efforts, a space on each side, the two corners) fits too, up to `MAX_WIDTH`.
    let longest = longest.max(picker.models.as_ref().map_or(0, |m| widest_border(m) + 4));
    let base = body.width.min(BASE_WIDTH);
    let room = body.width.saturating_sub(4).max(base);
    let width = u16::try_from(longest).unwrap_or(MAX_WIDTH).clamp(base, MAX_WIDTH).min(room);
    let inner = usize::from(width.saturating_sub(2));
    let height = u16::try_from(2 + picker.len() + picker.extra_lines(inner)).unwrap_or(u16::MAX).min(body.height);
    Rect::new(body.x + (body.width - width) / 2, body.y + (body.height - height) / 2, width, height)
}

/// The efforts of `name` as the border lists them: `esfuerzos low · medium`. Empty for AGY (each id already carries its level) and for a
/// model without any.
fn efforts_text(engine: &str, name: &str) -> String {
    let levels = models::efforts_for(engine, name);
    if models::effort_is_in_model(engine) || levels.is_empty() { String::new() } else { format!("esfuerzos {}", levels.join(" · ")) }
}

/// The text of step 2's bottom border: the rows hidden above and below the window (only the parts that apply), the keys and the
/// efforts of the model under the cursor. The efforts come last: a narrow modal clips them first.
fn models_border(step: &ModelStep, top: usize, shown: usize) -> String {
    let (above, below) = (top, step.rows.len().saturating_sub(top + shown));
    let mut parts: Vec<String> = Vec::new();
    if above > 0 {
        parts.push(format!("▲ {above} más"));
    }
    if below > 0 {
        parts.push(format!("▼ {below} más"));
    }
    parts.push(if step.launch.is_some() {
        if step.rows.is_empty() { "Esc cancela" } else { "Enter elige · Esc cancela" }
    } else if step.effort.is_some() { EFFORT_HINT } else { MODELS_HINT }.to_owned());
    // The rows of the effort modal are the efforts themselves: there is no list to add.
    if let Some(row) = step.rows.get(step.cursor).filter(|_| step.effort.is_none() && step.launch.is_none()) {
        let efforts = efforts_text(step.engine, row.name.as_ref());
        if !efforts.is_empty() {
            parts.push(efforts);
        }
    }
    parts.join(" · ")
}

/// The widest the border of step 2 gets for any cursor and window, so the modal does not change width while the cursor moves.
fn widest_border(step: &ModelStep) -> usize {
    if step.launch.is_some() { return "Enter elige · Esc cancela".chars().count(); }
    if step.effort.is_some() {
        return EFFORT_HINT.chars().count();
    }
    let efforts = step.rows.iter().map(|r| efforts_text(step.engine, r.name.as_ref()).chars().count()).max().unwrap_or(0);
    MODELS_HINT.chars().count() + if efforts > 0 { 3 + efforts } else { 0 }
}

/// The title of the modal's frame: the step 1 word, the name of the provider whose models step 2 lists, or the effort modal's own.
fn title(picker: &Picker) -> String {
    match picker.models.as_ref() {
        Some(step) => step.launch.as_ref().map(|(_, title)| title.clone()).or_else(|| step.effort.clone()).unwrap_or_else(|| step.engine.to_owned()),
        None => TITLE.to_owned(),
    }
}

/// How many model rows fit inside the modal `area` (the notice, when there is one, keeps its lines); at least one.
fn capacity(picker: &Picker, area: Rect) -> usize {
    let inner = theme::block(TITLE).inner(area);
    usize::from(inner.height).saturating_sub(picker.notice_lines(usize::from(inner.width)).len()).max(1)
}

/// First model row drawn when `cap` fit: the window moves only when the cursor leaves it, so moving back up does not shift the list.
fn window_top(step: &ModelStep, cap: usize) -> usize {
    let top = step.top.get().min(step.rows.len().saturating_sub(cap));
    let top = if step.cursor < top { step.cursor } else if step.cursor >= top + cap { step.cursor + 1 - cap } else { top };
    step.top.set(top);
    top
}

/// The row of the open step under `at` (a click): step 1's rows start under the modal's top border; step 2's also hold the window
/// the last frame drew, so a click lands on the model that was shown there. `None` on the border, on the text under the rows
/// and past the last row.
pub(super) fn row_at(picker: &Picker, modal: Rect, at: ratatui::layout::Position) -> Option<usize> {
    let inner = theme::block(TITLE).inner(modal);
    if !inner.contains(at) {
        return None;
    }
    let visual = usize::from(at.y - inner.y);
    match &picker.models {
        None => (visual < picker.rows.len()).then_some(visual),
        Some(step) => {
            let (cap, i) = (capacity(picker, modal), step.top.get().min(step.rows.len().saturating_sub(capacity(picker, modal))) + visual);
            (visual < cap && i < step.rows.len()).then_some(i)
        }
    }
}

/// One engine row as drawn (S19, S26): the text of `row_text` clipped to `width`, with the label (and its «(actual)» mark)
/// in the provider's brand colour and the availability in its own hue. The cursor row has the bright `❯`, is bold and
/// sits on the active background across the whole row (never REVERSED).
fn row_line(picker: &Picker, i: usize, width: usize) -> Line<'static> {
    let text = clip(&picker.row_text(i), width);
    let row = &picker.rows[i];
    let color = if row.label == "auto" { theme::NEUTRAL } else { theme::identity(row.label).color };
    let selected = i == picker.cursor;
    let mark = if picker.current.as_deref() == Some(row.label) { " (actual)".chars().count() } else { 0 };
    let label_end = 2 + row.label.chars().count() + mark;
    let chars: Vec<char> = text.chars().collect();
    let (gutter, rest) = chars.split_at(2.min(chars.len()));
    let (label, rest) = rest.split_at((label_end - 2).min(rest.len()));
    let weight = if selected { Modifier::BOLD } else { Modifier::empty() };
    let word = match row.word.as_str() {
        AVAILABLE => theme::EMERALD,
        UNAVAILABLE => theme::RUBY,
        _ if selected => theme::TEXT,
        _ => theme::MUTED,
    };
    let line = Line::from(vec![
        Span::styled(gutter.iter().collect::<String>(), Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)),
        Span::styled(label.iter().collect::<String>(), Style::new().fg(color).add_modifier(weight)),
        Span::styled(rest.iter().collect::<String>(), Style::new().fg(word)),
        Span::raw(" ".repeat(width.saturating_sub(chars.len()))),
    ]);
    if selected { line.style(Style::new().bg(theme::SELECTED_BG)) } else { line }
}

/// One model row of step 2: the display name in the provider's brand colour, the id and the marks after it, cut to `width` with the
/// same cursor styling as the engine rows.
fn model_line(picker: &Picker, step: &ModelStep, i: usize, width: usize) -> Line<'static> {
    let text = clip(&picker.row_text(i), width);
    let color = theme::identity(step.engine).color;
    let selected = i == step.cursor;
    let chars: Vec<char> = text.chars().collect();
    let (gutter, rest) = chars.split_at(2.min(chars.len()));
    let (name, rest) = rest.split_at(step.rows[i].display.chars().count().min(rest.len()));
    let weight = if selected { Modifier::BOLD } else { Modifier::empty() };
    let line = Line::from(vec![
        Span::styled(gutter.iter().collect::<String>(), Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)),
        Span::styled(name.iter().collect::<String>(), Style::new().fg(color).add_modifier(weight)),
        Span::styled(rest.iter().collect::<String>(), Style::new().fg(if selected { theme::TEXT } else { theme::MUTED })),
        Span::raw(" ".repeat(width.saturating_sub(chars.len()))),
    ]);
    if selected { line.style(Style::new().bg(theme::SELECTED_BG)) } else { line }
}

/// Dims what is under the modal (S26): every cell of `body` keeps its symbol and loses most of its colour, so the
/// floating window is the one bright thing on screen.
fn dim_backdrop(buf: &mut Buffer, body: Rect) {
    let body = body.intersection(buf.area);
    for y in body.y..body.y + body.height {
        for x in body.x..body.x + body.width {
            let cell = &mut buf[(x, y)];
            cell.fg = theme::mix(cell.fg, theme::CANVAS, 0.62);
            cell.bg = theme::mix(cell.bg, theme::SHADOW, 0.5);
            cell.modifier.remove(Modifier::BOLD);
        }
    }
}

/// The shadow the window casts on the backdrop: two columns to its right and one row under it, shifted like a light
/// from the upper left. Only cells inside `body` are touched.
fn cast_shadow(buf: &mut Buffer, body: Rect, area: Rect) {
    let body = body.intersection(buf.area);
    let right = Rect::new(area.x + area.width, area.y + 1, 2, area.height);
    let under = Rect::new(area.x + 2, area.y + area.height, area.width.saturating_sub(2), 1);
    for part in [right, under] {
        let part = part.intersection(body);
        for y in part.y..part.y + part.height {
            for x in part.x..part.x + part.width {
                let cell = &mut buf[(x, y)];
                cell.fg = theme::mix(cell.fg, theme::SHADOW, 0.7);
                cell.bg = theme::SHADOW;
            }
        }
    }
}

/// Draws the modal inside `body` (the area between the HUD and the input row) as a floating window (S26): the backdrop
/// is dimmed, the window casts a shadow, wears the lavender halo and sits on the lifted surface colour. Outside the
/// returned area only colours change, never a symbol.
pub(super) fn render(frame: &mut Frame, body: Rect, picker: &Picker) {
    let area = modal_area(body, picker);
    let inner = usize::from(area.width.saturating_sub(2));
    let mut border = None;
    let mut lines: Vec<Line> = match &picker.models {
        Some(step) => {
            let top = window_top(step, capacity(picker, area));
            let lines: Vec<Line> = (top..step.rows.len()).take(capacity(picker, area)).map(|i| model_line(picker, step, i, inner)).collect();
            border = Some(models_border(step, top, lines.len()));
            lines
        }
        None => {
            let mut lines: Vec<Line> = (0..picker.rows.len()).map(|i| row_line(picker, i, inner)).collect();
            lines.extend(wrap(&picker.selection(), inner).into_iter().map(|l| Line::styled(l, Style::new().fg(theme::MUTED))));
            lines
        }
    };
    lines.extend(picker.notice_lines(inner).into_iter().map(|l| Line::styled(l, Style::new().fg(theme::AMBER))));
    let mut block = theme::panel(&title(picker), theme::Halo::Lavender);
    if let Some(text) = border {
        block = block.title_bottom(Span::styled(format!(" {} ", clip(&text, inner.saturating_sub(2))), Style::new().fg(theme::AMBER)));
    } else if picker.chose {
        block = block.title_bottom(Span::styled(format!(" {CHOOSE_LATER} "), Style::new().fg(theme::AMBER)));
    }
    dim_backdrop(frame.buffer_mut(), body);
    cast_shadow(frame.buffer_mut(), body, area);
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block).style(Style::new().fg(theme::TEXT).bg(theme::SURFACE)), area);
}
