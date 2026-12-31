//! How the machines are drawn in rows of text: the cards of the right column and of the classic panel, and the single
//! line over the chat. Every machine shares the same columns, so the bars start and the numbers end at the same cell.
//!
//! ```text
//! ▣ Este PC            ● encendido
//! CPU   ▁▁▂▃▅▇▅▃▂▂▃▂▁▂▃        34%
//! RAM   ━━━━━━━────────   14/32 GB
//! Disco ━━━━━━━━━━━──── 352/477 GB
//! Windows · 16 CPU
//! ```
//!
//! What does not fit gives way in this order (`Form::ALL`): the air between machines, what each one has, a row for each
//! bar, and at the end everything but one row for each machine. The last row then says how many are missing.
use super::super::{cells, clip, clip_line, pad, span_cells, spread, theme};
use super::{load, Card, Fleet, Load, TITLE};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

/// The processor along time, from idle to full.
const STEPS: [&str; 7] = ["▁", "▂", "▃", "▄", "▅", "▆", "▇"];
/// Cells of the name of a bar, with the one after it.
const LABEL: usize = 6;
/// The shortest bar that says something, and the longest in a row shared by three.
const BAR_LEAST: usize = 4;
const BAR_SHARED: usize = 14;
/// From this width the three bars of a machine go side by side.
const WIDE: usize = 56;
/// The cells of a name that the word of its state never takes: without them, the mark says it alone.
const NAME_LEAST: usize = 8;

/// How much of each machine is said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// A row for each bar.
    Tall { air: bool, spec: bool },
    /// The three in one row.
    Low { air: bool, spec: bool },
    /// Everything in one row.
    Row,
}

impl Form {
    const ALL: [Form; 7] = [
        Form::Tall { air: true, spec: true }, Form::Tall { air: false, spec: true }, Form::Tall { air: false, spec: false },
        Form::Low { air: true, spec: true }, Form::Low { air: false, spec: true }, Form::Low { air: false, spec: false }, Form::Row,
    ];

    /// The forms for a column of `width` cells, the most complete first.
    fn of(width: usize) -> impl Iterator<Item = Form> {
        let wide = width >= WIDE;
        Self::ALL.into_iter().filter(move |form| match form {
            Form::Tall { .. } => !wide,
            // A narrow column would only repeat in words what the bars said better.
            Form::Low { air, spec } => wide || !(*air || *spec),
            Form::Row => true,
        })
    }

    fn air(self) -> bool { matches!(self, Form::Tall { air: true, .. } | Form::Low { air: true, .. }) }
}

impl Fleet {
    /// The machines in `height` rows of `width` cells, with as much of each one as fits.
    pub(in crate::tui) fn column(&self, width: usize, height: usize) -> Vec<Line<'static>> {
        if width == 0 || height == 0 { return Vec::new(); }
        let mut rows = Vec::new();
        for form in Form::of(width) {
            rows = self.rows(form, width);
            if rows.len() <= height { return rows; }
        }
        let left = rows.len() - (height - 1);
        rows.truncate(height - 1);
        rows.push(quiet(&format!("+{left} más: /nube"), width));
        rows
    }

    fn rows(&self, form: Form, width: usize) -> Vec<Line<'static>> {
        let value = self.cards.iter().flat_map(|card| [card.memory.as_ref(), card.disk.as_ref()]).flatten().map(|part| cells(&part.text)).fold(4, usize::max);
        let mut blocks: Vec<Vec<Line<'static>>> = self.cards.iter().map(|card| card.rows(form, width, value)).collect();
        let mut rest: Vec<Line<'static>> = Vec::new();
        if !self.others.is_empty() {
            if form != Form::Row { rest.push(quiet("Sin vincular", width)); }
            rest.extend(self.others.iter().map(|card| card.head(width, card.state(true))));
        }
        blocks.push(rest);
        // The notes ask for something or explain what is missing: only a machine is worth more than them.
        blocks.push(self.notes.iter().flat_map(|note| wrap(note.split(' '), " ", width)).map(|row| quiet(&row, width)).collect());
        let mut rows = Vec::new();
        for block in blocks.into_iter().filter(|block| !block.is_empty()) {
            if form.air() && !rows.is_empty() { rows.push(Line::raw("")); }
            rows.extend(block);
        }
        rows
    }

    /// The machines in one line over the chat, at the right of `width` cells: with the names of the numbers while they
    /// fit, and cut from the left when not even the numbers do.
    pub(in crate::tui) fn line(&self, width: usize) -> Line<'static> {
        let all = |named: bool, words: bool| {
            let mut spans: Vec<Span<'static>> = Vec::new();
            for card in &self.cards {
                if !spans.is_empty() { spans.push(Span::raw("    ")); }
                spans.push(Span::styled(format!("{} ", card.icon), ink(card.sign.colour())));
                if named { spans.push(Span::styled(format!("{} ", clip(&card.name, 16)), ink(theme::NEUTRAL))); }
                spans.extend(card.numbers(words));
            }
            spans
        };
        let forms = [(true, true), (false, true), (false, false)].map(|(named, words)| all(named, words));
        let [.., last] = &forms;
        let mut spans = forms.iter().find(|spans| span_cells(spans) <= width).unwrap_or(last).clone();
        while span_cells(&spans) > width && !spans.is_empty() { spans.remove(0); }
        Line::from(spans).right_aligned()
    }
}

impl Card {
    fn rows(&self, form: Form, width: usize, value: usize) -> Vec<Line<'static>> {
        let measured = self.cpu.is_some() || self.memory.is_some() || self.disk.is_some();
        let (tall, spec) = match form {
            Form::Row => return vec![self.head(width, if measured { self.brief() } else { self.state(true) })],
            Form::Tall { spec, .. } => (true, spec),
            Form::Low { spec, .. } => (false, spec),
        };
        let mut rows = vec![self.head(width, self.state(false))];
        if measured && tall {
            let bar = width.saturating_sub(LABEL + 1 + value);
            rows.extend(self.meters().into_iter().map(|meter| meter.row(bar, width)));
        } else if measured {
            rows.push(self.shared(width));
        }
        if spec { rows.extend(wrap(self.spec.iter().map(String::as_str), " · ", width).into_iter().take(2).map(|row| quiet(&row, width))); }
        for (text, asks) in self.foot.iter().filter(|(_, asks)| spec || *asks) {
            let tone = ink(if *asks { theme::AMBER } else { theme::MUTED });
            rows.extend(wrap(text.split(' '), " ", width).into_iter().map(|row| Line::styled(row, tone)));
        }
        rows
    }

    /// The machine and, at the right edge, `said`, which starts with the mark of its state.
    fn head(&self, width: usize, mut said: Vec<Span<'static>>) -> Line<'static> {
        let icon = Span::styled(format!("{} ", self.icon), ink(theme::NEUTRAL));
        let room = |said: &[Span<'static>]| width.saturating_sub(cells(&icon.content) + span_cells(said) + 1);
        if room(&said) < cells(&self.name).min(NAME_LEAST) { said.truncate(1); }
        let room = room(&said);
        let name = Span::styled(clip(&self.name, room), ink(theme::TEXT).add_modifier(Modifier::BOLD));
        let row = spread(vec![icon, name], said, width);
        clip_line(row.spans, width)
    }

    /// `● encendida`. `small` leaves the word quiet, for a row that is not the head of a card.
    fn state(&self, small: bool) -> Vec<Span<'static>> {
        let word = if small { theme::MUTED } else { theme::NEUTRAL };
        vec![Span::styled(format!("{} ", self.sign.mark()), ink(self.sign.colour())), Span::styled(self.said.clone(), ink(word))]
    }

    /// `● 34% · 61%`, for a machine in one row.
    fn brief(&self) -> Vec<Span<'static>> {
        let mut spans = vec![Span::styled(format!("{} ", self.sign.mark()), ink(self.sign.colour()))];
        spans.extend(self.numbers(false));
        spans
    }

    /// The processor and the memory in use in numbers, or the state of a machine that has none.
    pub(in crate::tui) fn numbers(&self, words: bool) -> Vec<Span<'static>> {
        let mut spans: Vec<Span<'static>> = Vec::new();
        for (name, used) in [("CPU ", self.cpu), ("RAM ", self.memory.as_ref().map(|part| part.used))] {
            let Some(used) = used else { continue };
            if !spans.is_empty() { spans.push(Span::styled(" · ", ink(theme::FAINT))); }
            if words { spans.push(Span::styled(name, ink(theme::MUTED))); }
            spans.push(Span::styled(format!("{used}%"), self.figure(used)));
        }
        if spans.is_empty() { spans.push(Span::styled(self.said.clone(), ink(theme::MUTED))); }
        spans
    }

    fn meters(&self) -> [Meter<'_>; 3] {
        let part = |label, part: Option<&super::Part>| Meter { card: self, label, used: part.map(|part| part.used), text: part.map(|part| part.text.clone()), trail: false };
        [
            Meter { card: self, label: "CPU", used: self.cpu, text: self.cpu.map(|used| format!("{used}%")), trail: true },
            part("RAM", self.memory.as_ref()),
            part("Disco", self.disk.as_ref()),
        ]
    }

    /// The three bars side by side; without room for them, their numbers, and the disk is the first to go.
    fn shared(&self, width: usize) -> Line<'static> {
        let meters: Vec<Meter<'_>> = self.meters().into_iter().filter(|meter| meter.used.is_some()).collect();
        let words: usize = meters.iter().map(|meter| cells(meter.label) + cells(meter.said()) + 2).sum::<usize>() + 3 * meters.len().saturating_sub(1);
        let bar = (width.saturating_sub(words) / meters.len().max(1)).min(BAR_SHARED);
        let mut spans: Vec<Span<'static>> = Vec::new();
        if bar >= BAR_LEAST {
            for meter in &meters {
                if !spans.is_empty() { spans.push(Span::raw("   ")); }
                spans.push(Span::styled(format!("{} ", meter.label), ink(theme::MUTED)));
                spans.extend(meter.drawn(bar));
                spans.push(Span::styled(format!(" {}", meter.said()), self.figure(meter.used.unwrap_or(0))));
            }
            return clip_line(spans, width);
        }
        for meter in &meters {
            let used = meter.used.unwrap_or(0);
            let mut next = if spans.is_empty() { Vec::new() } else { vec![Span::styled(" · ", ink(theme::FAINT))] };
            next.push(Span::styled(format!("{} ", meter.label), ink(theme::MUTED)));
            next.push(Span::styled(format!("{used}%"), self.figure(used)));
            if span_cells(&spans) + span_cells(&next) > width { break; }
            spans.extend(next);
        }
        Line::from(spans)
    }

    /// A number beside a bar: quiet while there is room, in the colour of the bar when there is little left, and faint
    /// when it is an old one.
    fn figure(&self, used: u8) -> Style {
        match load(used) {
            _ if !self.live => ink(theme::MUTED),
            Load::Calm => ink(theme::NEUTRAL),
            high => ink(heat(high)).add_modifier(Modifier::BOLD),
        }
    }
}

/// One of the measurements of a machine.
struct Meter<'a> {
    card: &'a Card,
    label: &'static str,
    used: Option<u8>,
    text: Option<String>,
    /// It is drawn along time instead of as a bar.
    trail: bool,
}

impl Meter<'_> {
    fn said(&self) -> &str { self.text.as_deref().unwrap_or("sin dato") }

    fn row(&self, bar: usize, width: usize) -> Line<'static> {
        let label = Span::styled(pad(self.label, LABEL), ink(theme::MUTED));
        let said = Span::styled(self.said().to_owned(), self.used.map_or(ink(theme::MUTED), |used| self.card.figure(used)));
        let mut left = vec![label];
        if bar >= BAR_LEAST && self.used.is_some() { left.extend(self.drawn(bar)); }
        clip_line(spread(left, vec![said], width).spans, width)
    }

    fn drawn(&self, bar: usize) -> Vec<Span<'static>> {
        let Some(used) = self.used else { return Vec::new() };
        let tone = |used: u8| if self.card.live { heat(load(used)) } else { theme::MUTED };
        if !self.trail {
            let filled = ((usize::from(used) * bar + 50) / 100).max(usize::from(used > 0)).min(bar);
            return vec![Span::styled("━".repeat(filled), ink(tone(used))), Span::styled("─".repeat(bar - filled), ink(theme::FAINT))];
        }
        // The newest at the right; before the first reading there is only the ground.
        let only = [used];
        let known: &[u8] = if self.card.trace.is_empty() { &only } else { &self.card.trace };
        let known = &known[known.len().saturating_sub(bar)..];
        let mut spans = vec![Span::styled(STEPS[0].repeat(bar - known.len()), ink(theme::FAINT))];
        spans.extend(known.iter().map(|used| Span::styled(STEPS[(usize::from(*used) * (STEPS.len() - 1) + 50) / 100], ink(tone(*used)))));
        spans
    }
}

fn ink(colour: Color) -> Style { Style::new().fg(colour) }

fn heat(load: Load) -> Color {
    match load {
        Load::Calm => theme::CALM,
        Load::High => theme::AMBER,
        Load::Full => theme::RUBY,
    }
}

fn quiet(text: &str, width: usize) -> Line<'static> {
    Line::styled(clip(text, width), ink(theme::MUTED))
}

/// `parts` joined by `glue` in rows of `width` cells, without breaking any of them but the ones that are longer than a row.
fn wrap<'a>(parts: impl Iterator<Item = &'a str>, glue: &str, width: usize) -> Vec<String> {
    let mut rows: Vec<String> = Vec::new();
    for part in parts {
        match rows.last_mut() {
            Some(row) if cells(row) + cells(glue) + cells(part) <= width => { row.push_str(glue); row.push_str(part); }
            _ => rows.push(clip(part, width)),
        }
    }
    rows
}

// ---- the two names over the corner ----------------------------------------------------------------------------------

const TABS: [&str; 2] = ["CUOTAS", "EQUIPOS"];
const KEY: &str = "F8";
const GAP: usize = 2;

/// `CUOTAS  EQUIPOS        F8`: what the corner shows, bright, and what it could show instead.
pub(in crate::tui) fn tabs(machines: bool, width: usize) -> Line<'static> {
    let name = |at: usize| {
        let on = usize::from(machines) == at;
        Span::styled(TABS[at], if on { ink(theme::TEXT).add_modifier(Modifier::BOLD) } else { ink(theme::MUTED) })
    };
    let names = vec![name(0), Span::raw(" ".repeat(GAP)), name(1)];
    let key = vec![Span::styled(KEY, ink(theme::MUTED))];
    if span_cells(&names) + 1 + span_cells(&key) > width { return clip_line(names, width); }
    spread(names, key, width)
}

/// What a click `x` cells after the start of the names asks for: whether it is the machines.
pub(in crate::tui) fn tab_at(x: u16) -> Option<bool> {
    let (x, first) = (usize::from(x), cells(TABS[0]));
    let second = first + GAP;
    if x < first { Some(false) } else if (second..second + cells(TABS[1])).contains(&x) { Some(true) } else { None }
}

/// What the title of the classic panel says at its right, when it has room: the name of the other view and its key.
pub(in crate::tui) fn hint(machines: bool, width: u16) -> Option<Line<'static>> {
    let other = if machines { super::super::TITLE } else { TITLE };
    (width >= 34).then(|| Line::from(Span::styled(format!(" {KEY} {} ", other.to_lowercase()), ink(theme::MUTED))).right_aligned())
}
