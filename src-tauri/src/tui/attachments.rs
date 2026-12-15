//! The images that go with the message being written (docs/aether-images.md): what the composer shows of each one over the
//! text (its name, its size and the `✕` that takes it out), what will happen with them when the model does not see, the
//! image files a message names by their path, and the file picker of «+ Adjuntar».
//!
//! The chips of the line are the one list of what is attached (`keys` rule 14); everything here reads or edits that line.
use super::commands::clip;
use super::keys::{Action, State};
use super::theme;
use crate::aether::images;
use crate::assistant::vision::Sight;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use std::io::Read;
use std::ops::Range;
use std::path::Path;

pub(crate) mod dialog;
#[cfg(test)]
mod tests;

/// The names an attached image may have; its bytes decide later (`aether::images`).
const EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];
/// What opens the model selector, at the end of the notice.
const CHANGE: &str = " Cambiar modelo ";
const CLOSE: &str = " ✕ ";
/// How far into a file its dimensions are looked for: past the largest thumbnail a camera leaves before them.
const HEAD: u64 = 512 * 1024;

/// What the composer says of one image, read once, when it is attached.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    pub(crate) name: String,
    size: Option<(u32, u32)>,
    bytes: u64,
    /// Why it would not go with the message.
    refused: Option<String>,
}

impl Facts {
    pub(crate) fn of(path: &str) -> Self {
        let file = Path::new(path);
        let name = file.file_name().map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into_owned());
        match images::check(file) {
            Ok(bytes) => {
                let mut head = Vec::new();
                let read = std::fs::File::open(file).and_then(|file| file.take(HEAD).read_to_end(&mut head));
                Self { name, size: read.ok().and_then(|_| dimensions(&head)), bytes, refused: None }
            }
            Err(why) => Self { name, refused: Some(why), ..Self::default() },
        }
    }

    /// The same image in fewer and fewer cells.
    fn label(&self, number: usize, level: usize) -> (String, String) {
        let name = clip(&self.name, match level { 0 | 1 => 40, 2 => 24, _ => 12 });
        let size = self.size.filter(|_| level == 0).map(|(width, height)| format!(" {width}×{height}")).unwrap_or_default();
        let bytes = if level < 2 && self.refused.is_none() { format!(" {}", weight(self.bytes)) } else { String::new() };
        (format!("#{number} {name}"), format!("{size}{bytes}"))
    }
}

fn weight(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KB", bytes.div_ceil(1024)),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0).replace('.', ","),
    }
}

/// Width and height, from the first bytes of a PNG, GIF, WebP or JPEG.
fn dimensions(head: &[u8]) -> Option<(u32, u32)> {
    let be = |at: usize| Some(u32::from(u16::from_be_bytes(head.get(at..at + 2)?.try_into().ok()?)));
    let le = |at: usize| Some(u32::from(u16::from_le_bytes(head.get(at..at + 2)?.try_into().ok()?)));
    let le24 = |at: usize| Some(le(at)? | u32::from(*head.get(at + 2)?) << 16);
    let size = match images::sniff(head)? {
        "image/png" => (be(16)? << 16 | be(18)?, be(20)? << 16 | be(22)?),
        "image/gif" => (le(6)?, le(8)?),
        "image/webp" => match head.get(12..16)? {
            b"VP8X" => (le24(24)? + 1, le24(27)? + 1),
            b"VP8L" => { let bits = le(21)? | le(23)? << 16; ((bits & 0x3FFF) + 1, (bits >> 14 & 0x3FFF) + 1) }
            b"VP8 " => (le(26)? & 0x3FFF, le(28)? & 0x3FFF),
            _ => return None,
        },
        _ => {
            // JPEG: from segment to segment until the one that starts the frame.
            let mut at = 2;
            loop {
                let marker = *head.get(at + 1)?;
                if *head.get(at)? != 0xFF { return None; }
                match marker {
                    0xFF => at += 1,
                    0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => break (be(at + 7)?, be(at + 5)?),
                    0x01 | 0xD0..=0xD8 => at += 2,
                    _ => at += 2 + be(at + 2)? as usize,
                }
            }
        }
    };
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// Who answers the message, as far as images go; the loop reads it from the panel before each frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Eyes {
    pub(crate) model: String,
    pub(crate) sight: Sight,
    /// Who reads them when the model does not see, with every provider they may reach (`Assistant::who_reads`).
    pub(crate) reader: Option<String>,
}

/// One of the rows under the images.
struct Notice {
    /// The same words in fewer and fewer cells: who reads is the last thing to be cut.
    said: Vec<String>,
    color: Color,
    /// Another model would solve it.
    change: bool,
}

/// What will happen with the images: first who reads them when the model does not see, then why one would not be sent.
fn notices(state: &State) -> Vec<Notice> {
    let attached = state.attachments();
    let going = attached.iter().filter(|(_, facts)| facts.refused.is_none()).count().min(images::MAX_IMAGES);
    let mut out: Vec<Notice> = state.eyes.as_ref().filter(|_| going > 0).and_then(|eyes| eyes.notice(going == 1)).into_iter().collect();
    // A message held by Enter so that this is read before it goes.
    if let Some(notice) = out.first_mut().filter(|_| state.held) {
        let plain = notice.said.clone();
        notice.said = plain.iter().map(|text| format!("{text} Enter envía.")).chain(plain.last().cloned()).collect();
    }
    let refused = if let Some((number, facts)) = attached.iter().find(|(_, facts)| facts.refused.is_some()) {
        Some(format!("#{number} no se enviará: {}.", facts.refused.as_deref().unwrap_or_default()))
    } else if attached.len() > images::MAX_IMAGES {
        Some(format!("{}: las demás no se enviarán.", capital(images::TOO_MANY)))
    } else if attached.iter().map(|(_, facts)| facts.bytes).sum::<u64>() > images::MAX_TOTAL_BYTES {
        Some(format!("{}: alguna no se enviará.", capital(images::TOO_MUCH)))
    } else { None };
    out.extend(refused.map(|text| Notice { said: vec![text], color: theme::RUBY, change: false }));
    out
}

impl Eyes {
    fn notice(&self, one: bool) -> Option<Notice> {
        let Self { model, sight, reader } = self;
        let (it, them, capitalised) = if one { ("la", "la leerá", "La leerá") } else { ("las", "las leerá", "Las leerá") };
        let (said, color) = match (sight, reader) {
            (Sight::Yes, _) => return None,
            (Sight::No, Some(reader)) => (vec![format!("{model} no ve imágenes: {them} {reader}."), format!("No ve imágenes: {them} {reader}."), format!("{capitalised} {reader}.")], theme::NEUTRAL),
            (Sight::No, None) => (vec![format!("{model} no ve imágenes y nadie {it} leerá (/vision)."), format!("Nadie {it} leerá (/vision).")], theme::AMBER),
            (Sight::Unknown, Some(reader)) => (vec![format!("{model} quizá no vea imágenes; si no, {them} {reader}."), format!("Si no ve imágenes, {them} {reader}."), format!("Si no {it} ve: {reader}.")], theme::NEUTRAL),
            (Sight::Unknown, None) => (vec![format!("{model} quizá no vea imágenes.")], theme::AMBER),
        };
        Some(Notice { said, color, change: true })
    }

    /// What the chat says when the images it already has pass to a model that does not see them: who reads them if a question
    /// needs it, said before any question. `None` when nobody else would get them.
    pub(crate) fn of_the_chat(&self) -> Option<String> {
        let Self { model, sight, reader } = self;
        let reader = reader.as_ref()?;
        match sight {
            Sight::Yes => None,
            Sight::No => Some(format!("{model} no ve imágenes: las de este chat las leerá {reader}.")),
            Sight::Unknown => Some(format!("Si {model} no ve imágenes, las de este chat las leerá {reader}.")),
        }
    }
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// The rows the composer needs for them: none without an image.
pub(super) fn rows(state: &State) -> u16 {
    if state.attachments().is_empty() { 0 } else { 1 + notices(state).len() as u16 }
}

/// The rows of `area` they take, its first ones, and what is left for the text: always one row at least, so a short
/// composer leaves the notices out first, from the last one, and then the images.
pub(super) fn split(state: &State, area: Rect) -> (Rect, Rect) {
    let taken = rows(state).min(area.height.saturating_sub(1));
    (Rect { height: taken, ..area }, Rect { y: area.y + taken, height: area.height - taken, ..area })
}

/// One image of the first row: its cells, those of its `✕`, its place in the line and what it reads.
struct Item { name: Rect, close: Rect, at: usize, label: (String, String), refused: bool }

/// The images in the widest form that fits them all; what does not fit even in the shortest is counted at the end.
fn items(area: Rect, state: &State) -> (Vec<Item>, Option<(Rect, String)>) {
    let attached = state.attachments();
    let width = |text: &str| Line::from(text).width() as u16;
    let cells = |level: usize, (number, facts): &(usize, &Facts)| {
        let label = facts.label(*number, level);
        (width(&label.0) + width(&label.1), label)
    };
    let room = area.width.saturating_sub(2);
    let level = (0..3).find(|level| attached.iter().map(|one| cells(*level, one).0 + width(CLOSE)).sum::<u16>() <= room).unwrap_or(3);
    let (mut x, end) = (area.x + 2, area.right());
    let mut items = Vec::new();
    for (at, one) in attached.iter().enumerate() {
        let (named, label) = cells(level, one);
        let left = attached.len() - at;
        // The count of the ones left out needs its cells too.
        let count = if left > 1 { 4 } else { 0 };
        if x + named + width(CLOSE) + count > end {
            let text = format!("+{left}");
            return (items, Some((Rect::new(x.min(end), area.y, width(&text).min(end.saturating_sub(x)), 1), text)));
        }
        let name = Rect::new(x, area.y, named, 1);
        let close = Rect::new(name.right(), area.y, width(CLOSE), 1);
        x = close.right();
        items.push(Item { name, close, at, label, refused: one.1.refused.is_some() });
    }
    (items, None)
}

/// The notices that have a row, each in the longest words that fit, and the cells of «Cambiar modelo» when it is offered and
/// leaves them whole.
fn notice_rows(area: Rect, state: &State) -> Vec<(String, Color, Option<Rect>)> {
    let room = usize::from(area.width.saturating_sub(2));
    let width = |text: &String| Line::from(text.as_str()).width();
    (area.y + 1..area.bottom()).zip(notices(state)).map(|(y, notice)| {
        let beside = notice.said.iter().find(|text| notice.change && width(text) + 1 + CHANGE.len() <= room);
        let text = beside.or_else(|| notice.said.iter().find(|text| width(text) <= room)).cloned()
            .unwrap_or_else(|| clip(notice.said.last().map_or("", String::as_str), room));
        let button = beside.map(|text| Rect::new(area.x + 3 + width(text) as u16, y, CHANGE.len() as u16, 1));
        (text, notice.color, button)
    }).collect()
}

pub(super) fn draw(frame: &mut Frame, area: Rect, state: &State) {
    if area.height == 0 || area.width < 8 { return; }
    let bar = Span::styled("▎", Style::new().fg(theme::LAVENDER));
    for y in area.y..area.bottom() { frame.render_widget(Paragraph::new(bar.clone()), Rect::new(area.x, y, 1, 1)); }
    let (items, more) = items(area, state);
    for item in items {
        let name = if item.refused { theme::RUBY } else { theme::TEXT };
        let label = Line::from(vec![Span::styled(item.label.0, Style::new().fg(name)), Span::styled(item.label.1, Style::new().fg(theme::MUTED))]);
        frame.render_widget(Paragraph::new(label), item.name);
        frame.render_widget(Paragraph::new(Span::styled(CLOSE, Style::new().fg(theme::NEUTRAL))), item.close);
    }
    if let Some((rect, text)) = more { frame.render_widget(Paragraph::new(Span::styled(text, Style::new().fg(theme::MUTED))), rect); }
    for (y, (text, color, change)) in (area.y + 1..).zip(notice_rows(area, state)) {
        frame.render_widget(Paragraph::new(Span::styled(text, Style::new().fg(color))), Rect::new(area.x + 2, y, area.width - 2, 1));
        if let Some(rect) = change { frame.render_widget(Paragraph::new(Span::styled(CHANGE, Style::new().fg(theme::CYAN))), rect); }
    }
}

/// A click on the rows `draw` drew: the `✕` of an image takes it out, «Cambiar modelo» opens the selector of `/model`.
pub(super) fn click(area: Rect, at: Position, state: &mut State) -> Option<Action> {
    if !area.contains(at) || area.width < 8 { return None; }
    if let Some(item) = items(area, state).0.into_iter().find(|item| item.close.contains(at)) { return Some(state.detach(item.at)); }
    notice_rows(area, state).into_iter().filter_map(|(_, _, change)| change).any(|rect| rect.contains(at)).then(|| Action::Command("model".into()))
}

/// The image files `text` names with their whole path, in order: where each stands, its quotes included, and the path. Only
/// files that exist, and never a network path, mapped to a letter or not: reading a message must not wait for another
/// computer.
pub(crate) fn written(text: &str) -> Vec<(Range<usize>, String)> {
    let mut found: Vec<(Range<usize>, String)> = Vec::new();
    let mut from = 0;
    while let Some(start) = root(text, from) {
        from = start + 1;
        if remote(&text[start..]) { continue; }
        let Some(end) = image_end(&text[start..]).map(|len| start + len) else { continue };
        // The quote that closes one path does not open the next.
        let free = found.last().is_none_or(|(range, _)| range.end < start);
        let quoted = free && text[..start].ends_with(['"', '\'', '`']) && text[end..].starts_with(&text[start - 1..start]);
        let range = if quoted { start - 1..end + 1 } else { start..end };
        from = range.end;
        found.push((range, text[start..end].to_owned()));
    }
    found
}

/// Where the next whole path starts: `C:\` or `C:/` here, `/` elsewhere, never in the middle of a word or of an address.
fn root(text: &str, from: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    (from..bytes.len()).find(|&at| {
        let before = text.get(..at).and_then(|before| before.chars().next_back());
        if cfg!(windows) {
            bytes[at].is_ascii_alphabetic() && bytes.get(at + 1) == Some(&b':') && matches!(bytes.get(at + 2), Some(b'\\' | b'/'))
                && before.is_none_or(|c| !c.is_alphanumeric())
        } else {
            bytes[at] == b'/' && bytes.get(at + 1).is_some_and(|next| *next != b'/') && before.is_none_or(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '('))
        }
    })
}

/// Whether the drive `path` starts with is another computer's.
#[cfg(windows)]
fn remote(path: &str) -> bool { crate::terminal::sys::is_remote_drive(path.as_bytes()[0] as char) }

#[cfg(not(windows))]
fn remote(_: &str) -> bool { false }

/// How long the path at the start of `text` is: up to the first image extension that ends the name of a file that exists,
/// so a name with blanks needs no quotes.
fn image_end(text: &str) -> Option<usize> {
    let reach = text.char_indices().skip(2).find(|(at, c)| *at > 1_000 || c.is_control() || matches!(c, '"' | '<' | '>' | '|' | '*' | '?' | ':')).map_or(text.len(), |(at, _)| at);
    let line = &text[..reach];
    line.match_indices('.').filter_map(|(dot, _)| {
        let rest = &line[dot + 1..];
        let extension = EXTENSIONS.iter().filter(|known| rest.get(..known.len()).is_some_and(|said| said.eq_ignore_ascii_case(known))).map(|known| known.len()).max()?;
        rest[extension..].chars().next().is_none_or(|next| !next.is_alphanumeric()).then_some(dot + 1 + extension)
    }).take(8).find(|end| Path::new(&line[..*end]).is_file())
}

/// The images of a paste that is nothing but their paths, as a drag of several files types them.
pub(crate) fn only_images(paste: &str) -> Option<Vec<String>> {
    let found = written(paste);
    let mut at = 0;
    for (range, _) in &found {
        if !paste[at..range.start].trim().is_empty() { return None; }
        at = range.end;
    }
    (!found.is_empty() && paste[at..].trim().is_empty()).then(|| found.into_iter().map(|(_, path)| path).collect())
}
