//! Only the projection is folded. The cache still owns the complete Markdown rows;
//! identical answers share those rows but do not share their open sections.
use super::{base, Line, Modifier, Span, LAVENDER, MUTED};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Default, Debug)]
pub(super) struct Details {
    pub replies: VecDeque<Expansion>,
    pub focus: Option<(usize, usize)>,
    pub searching: bool,
    /// Presentation-only answer annotations keyed by their current log entry index.
    pub answer_meta: HashMap<usize, AnswerMeta>,
    /// Long user entries expanded by the existing detail-toggle input path.
    pub user_expanded: HashSet<usize>,
}

impl Details {
    /// Metadata follows its entry when an earlier divider or temporary row moves.
    pub(super) fn entry_shift(&mut self, at: usize, inserted: bool) {
        let remap = |index: usize| {
            if index < at { Some(index) }
            else if inserted { Some(index + 1) }
            else if index == at { None }
            else { Some(index - 1) }
        };
        self.answer_meta = std::mem::take(&mut self.answer_meta).into_iter()
            .filter_map(|(index, meta)| remap(index).map(|i| (i, meta))).collect();
        self.user_expanded = std::mem::take(&mut self.user_expanded).into_iter()
            .filter_map(remap).collect();
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct AnswerMeta {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub elapsed_ms: Option<u64>,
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
    /// Number of citation links in a source footer; `None` when the body has no countable references.
    pub source_count: Option<usize>,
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
            .iter().any(|word| title.starts_with(word) && *word != "fuentes");
        let urgent = lines.iter().any(|line| needs_attention(line));
        let sources = title.starts_with("fuentes").then(|| count_sources(&lines[1..])).flatten();
        heading.source_count = sources;
        // The sources of a turn are a footnote: always a fold of their own, whatever their rows say.
        let source_footer = sources.is_some_and(|count| count > 0);
        if (source_footer || (!short && !protected && !urgent)) && !title.is_empty() && lines[1..].iter().any(|s| !s.trim().is_empty()) {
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

fn count_sources(lines: &[&str]) -> Option<usize> {
    let links: usize = lines.iter().map(|line| line.match_indices("](").count()).sum();
    if links > 0 { return Some(links); }
    let items = lines.iter().filter(|line| {
        let line = line.trim();
        line.starts_with("- ") || line.starts_with("* ") || line.starts_with("+ ")
            || line.starts_with("[1]") || line.starts_with("[2]") || line.starts_with("[3]")
    }).count();
    (items > 0).then_some(items)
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
    /// Cells a row of the answer has after its margin and its indent: what the footnote may take.
    pub room: usize,
    /// What the engine reported about this answer (`speakers::answer_facts`). Read on demand: beside the sources once
    /// they are open.
    pub facts: Option<String>,
    /// The model of this answer when it is not the one that gave the answer before it: the one fact said unasked.
    pub switched: Option<String>,
}

impl View<'_> {
    pub fn project(&mut self, rows: &[Line<'static>], headings: &[Heading]) -> Vec<Line<'static>> {
        let Some(open) = self.state.replies.get(self.reply) else { return rows.to_vec() };
        let mut out = Vec::new();
        let mut from = 0;
        for h in headings {
            let toggled = open.toggles.contains(&h.source);
            out.extend_from_slice(&rows[from..h.first]);
            let first = out.len();
            // The sources are closed until asked for, even under a reply that was being read while it arrived.
            let expanded = self.state.searching || if h.source_count.is_some() { toggled } else { open.keep_reading ^ toggled };
            if let Some(count) = h.source_count {
                // One quiet row, whatever the heading said and however many rows it took.
                let mut title = rows[h.first].clone();
                title.spans.truncate(2);
                title.spans.extend(self.footnote(count, expanded));
                out.push(title);
            } else {
                out.extend_from_slice(&rows[h.first..h.body]);
                // The mark replaces the two-cell indent, never the title's text.
                out[first].spans[1] = Span::styled(if expanded { "▾ " } else { "▸ " }, base().fg(LAVENDER).add_modifier(Modifier::BOLD));
            }
            // Relative row here. The log converts it to a bottom-relative offset.
            self.titles.push(Title { id: (self.reply, h.source), up: first, height: out.len() - first });
            from = if expanded { h.body } else { h.end };
        }
        out.extend_from_slice(&rows[from..]);
        out
    }

    /// The row the sources of a turn fold into: how many there are and, once open, what the engine reported about the
    /// answer. Closed it names the model only when the answer came from another one than the answer before it.
    fn footnote(&mut self, count: usize, expanded: bool) -> Vec<Span<'static>> {
        let quiet = base().fg(MUTED);
        let mut words = if count == 1 { "1 fuente consultada".to_owned() } else { format!("{count} fuentes consultadas") };
        let said = if expanded { self.facts.clone().or_else(|| self.switched.clone()) } else { self.switched.clone() };
        // Said here, or part of what the open sources say: never a row of its own as well.
        self.switched = None;
        if let Some(said) = said { words = format!("{words} · {said}"); }
        vec![
            Span::styled(if expanded { "▾ " } else { "▸ " }, base().fg(LAVENDER)),
            Span::styled(super::tool_cell_clip(&words, self.room.saturating_sub(2)), quiet),
        ]
    }

    /// Under an answer with no sources to fold, a change of model is a quiet row of its own.
    pub fn close(&mut self, rows: &mut Vec<Line<'static>>) {
        let Some(model) = self.switched.take() else { return };
        let Some(lead) = rows.first().and_then(|row| row.spans.first()).cloned() else { return };
        rows.push(Line::from(vec![lead, Span::styled("  ", base()), Span::styled(super::tool_cell_clip(&model, self.room), base().fg(MUTED))]));
    }
}
