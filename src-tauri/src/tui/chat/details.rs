//! Only the projection is folded. The cache still owns the complete Markdown rows;
//! identical answers share those rows but do not share their open sections.
use super::{base, Line, Modifier, Span, LAVENDER};
use std::collections::{HashSet, VecDeque};

#[derive(Default, Debug)]
pub(super) struct Details {
    pub replies: VecDeque<Expansion>,
    pub focus: Option<(usize, usize)>,
    pub searching: bool,
}

#[derive(Default, Debug)]
pub(super) struct Expansion {
    pub keep_reading: bool,
    pub toggles: HashSet<usize>,
}

#[derive(Debug)]
pub(super) struct Heading {
    pub source: usize,
    pub first: usize,
    pub body: usize,
    pub end: usize,
}

// Errors and confirmation cards never enter this projection. In free-form replies,
// keep the whole section visible for failure prose as well as explicit warning labels.
fn needs_attention(line: &str) -> bool {
    let lower = line.to_lowercase().replace(['*', '`', '_'], "");
    [
        "?", "¿", "⚠", "error", "fall", "fracaso", "sin éxito", "no se pudo", "no se puede",
        "no pud", "no pued", "no fue posible", "no se logró", "no logré", "imposible", "denegad",
        "sin permiso", "no autorizado", "failed", "failure", "could not", "cannot", "unable to",
        "peligro", "riesgo", "aviso", "atención", "atencion", "advertencia", "precaución",
        "cuidado", "alerta", "danger", "warning", "caution", "attention", "confirm", "aproba",
        "autoriza", "necesito tu", "requiere tu", "irreversible", "destructiv", "truncad",
        "elimina", "borra", "perderás", "se perder", "delete ",
    ].iter().any(|word| lower.contains(word))
}

// Called only for final answers, after the Markdown parser ruled out code and tables.
pub(super) fn eligible(text: &str, rows: usize, headings: &mut Vec<Heading>) {
    if headings.is_empty() { return; }
    let source: Vec<_> = text.split('\n').collect();
    let (mut next, mut end) = (source.len(), rows);
    let short = headings.len() == 1 && text.chars().take(80).count() < 80 && source.len() <= 3;
    for heading in headings.iter_mut().rev() {
        let lines = &source[heading.source..next];
        let title = lines[0].trim_start_matches([' ', '\t', '#', '*', '_', '`']).to_lowercase();
        let protected = ["conclusi", "resumen", "conclusion", "summary", "respuesta", "fuentes", "resultado"]
            .iter().any(|word| title.starts_with(word));
        let urgent = lines.iter().any(|line| needs_attention(line));
        if !short && !protected && !urgent && !title.is_empty() && lines[1..].iter().any(|s| !s.trim().is_empty()) {
            heading.end = end;
        }
        next = heading.source;
        end = heading.first;
    }
    if let Some(first) = headings.first_mut() {
        if source[..first.source].iter().all(|line| line.trim().is_empty()) { first.end = 0; }
    }
    headings.retain(|h| h.first > 0 && h.body < h.end);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Title {
    pub id: (usize, usize),
    pub up: usize,
    pub height: usize,
}

pub(super) struct View<'a> {
    pub reply: usize,
    pub state: &'a Details,
    pub titles: Vec<Title>,
}

impl View<'_> {
    pub fn project(&mut self, rows: &[Line<'static>], headings: &[Heading]) -> Vec<Line<'static>> {
        let Some(open) = self.state.replies.get(self.reply) else { return rows.to_vec() };
        let mut out = Vec::new();
        let mut from = 0;
        for h in headings {
            let expanded = self.state.searching || (open.keep_reading ^ open.toggles.contains(&h.source));
            out.extend_from_slice(&rows[from..h.first]);
            let first = out.len();
            out.extend_from_slice(&rows[h.first..h.body]);
            // The mark replaces the two-cell indent, never the title's text.
            out[first].spans[1] = Span::styled(if expanded { "▾ " } else { "▸ " }, base().fg(LAVENDER).add_modifier(Modifier::BOLD));
            // Relative row here. The log converts it to a bottom-relative offset.
            self.titles.push(Title { id: (self.reply, h.source), up: first, height: h.body - h.first });
            from = if expanded { h.body } else { h.end };
        }
        out.extend_from_slice(&rows[from..]);
        out
    }
}
