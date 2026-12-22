//! What `/benchmarks` prints: the measured answers of the chat and of the agents, compared by model, agent or provider
//! (`persistence::response_benchmarks::compare`). One aligned table per origin, over the whole width of the chat; where it does
//! not fit, each group takes its own lines. An unknown figure is a dash, never a 0.
use super::usage_card::{fmt_elapsed, fmt_tokens, fmt_usd};
use super::{base, margin, INDENT, TEXT};
use crate::persistence::response_benchmarks::{Group, Origin};
use crate::tui::{last, theme};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};

/// Answers a group needs before its figures can be called the best of a column: one lucky answer proves nothing.
const MIN_ANSWERS: u64 = 3;
const GAP: usize = 2;
const MAX_LABEL: usize = 40;
const BEST: &str = "★";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) struct BenchmarkCard {
    pub(in crate::tui) title: String,
    /// What the first column names: `modelo`, `agente` or `proveedor`.
    pub(in crate::tui) what: &'static str,
    pub(in crate::tui) groups: Vec<Group>,
}

/// One figure of a group: its column, how it is written, and whether less of it is better.
struct Column { head: &'static str, in_words: &'static str, value: fn(&Group) -> Option<u64>, write: fn(&Group, u64) -> String, less_is_better: bool }

fn number(_: &Group, n: u64) -> String { fmt_tokens(n) }
fn time(_: &Group, n: u64) -> String { fmt_elapsed(n) }

const COLUMNS: [Column; 10] = [
    Column { head: "respuestas", in_words: "respuestas", value: |g| Some(g.ok + g.errors + g.cancelled), write: number, less_is_better: false },
    Column { head: "fallos", in_words: "fallos", value: |g| Some(g.errors), write: number, less_is_better: false },
    Column { head: "primera", in_words: "primera", value: |g| g.first_ms, write: time, less_is_better: true },
    Column { head: "total", in_words: "total", value: |g| g.total_ms, write: time, less_is_better: true },
    Column { head: "coste", in_words: "coste", value: |g| g.cost_micro_usd, write: |g, n| format!("{}{}", if g.charged { "" } else { "≈ " }, fmt_usd(n)), less_is_better: true },
    Column { head: "entrada", in_words: "tokens de entrada", value: |g| g.input, write: number, less_is_better: false },
    Column { head: "salida", in_words: "tokens de salida", value: |g| g.output, write: number, less_is_better: false },
    Column { head: "caché", in_words: "caché", value: |g| g.cache_percent, write: |_, n| format!("{n}%"), less_is_better: false },
    Column { head: "palabras", in_words: "palabras", value: |g| g.words, write: number, less_is_better: false },
    Column { head: "formato", in_words: "formato", value: |g| g.elements, write: number, less_is_better: false },
];

fn cells(text: &str) -> usize { Line::from(text).width() }

fn origin_name(origin: Origin) -> &'static str { match origin { Origin::Chat => "Chat de AETHER", Origin::Agent => "Agentes" } }

/// The lowest figure of `column` among the groups that can be compared, when there are at least two of them.
fn best(groups: &[&Group], column: &Column) -> Option<u64> {
    if !column.less_is_better { return None; }
    let known: Vec<u64> = groups.iter().filter(|g| g.ok >= MIN_ANSWERS).filter_map(|g| (column.value)(g)).collect();
    if known.len() < 2 { None } else { known.into_iter().min() }
}

pub(in crate::tui) fn render(card: &BenchmarkCard, inner: usize) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = last::wrap(&format!("▸ {}", card.title), inner.max(1)).into_iter()
        .map(|l| Line::from(vec![margin(), Span::styled(l, base().fg(theme::LAVENDER).add_modifier(Modifier::BOLD))])).collect();
    let width = inner.saturating_sub(INDENT).max(1);
    let mut put = |spans: Vec<Span<'static>>| {
        let mut line = vec![margin(), Span::styled(" ".repeat(INDENT), base())];
        line.extend(spans);
        lines.push(Line::from(line));
    };
    let muted = base().fg(theme::MUTED);
    let mut starred = false;
    for origin in [Origin::Chat, Origin::Agent] {
        let groups: Vec<&Group> = card.groups.iter().filter(|g| g.origin == origin).collect();
        if groups.is_empty() { continue; }
        put(vec![Span::styled(last::wrap(origin_name(origin), width).join(" "), base().fg(theme::CYAN).add_modifier(Modifier::BOLD))]);
        // Every figure once, and whether it is the best of its column.
        let bests: Vec<Option<u64>> = COLUMNS.iter().map(|c| best(&groups, c)).collect();
        let figures: Vec<Vec<(String, bool)>> = groups.iter().map(|g| COLUMNS.iter().zip(&bests).map(|(c, best)| match (c.value)(g) {
            None => ("—".to_owned(), false),
            Some(n) => {
                let wins = *best == Some(n) && g.ok >= MIN_ANSWERS;
                (format!("{}{}", if wins { format!("{BEST} ") } else { String::new() }, (c.write)(g, n)), wins)
            }
        }).collect()).collect();
        starred |= figures.iter().flatten().any(|(_, wins)| *wins);
        let widths: Vec<usize> = COLUMNS.iter().enumerate()
            .map(|(i, c)| figures.iter().map(|row| cells(&row[i].0)).chain([cells(c.head)]).max().unwrap_or(0)).collect();
        let label_w = groups.iter().map(|g| cells(&g.label)).chain([cells(card.what)]).max().unwrap_or(0);
        let figure = |(text, wins): &(String, bool)| Span::styled(text.clone(), if *wins { base().fg(theme::EMERALD).add_modifier(Modifier::BOLD) } else { base().fg(TEXT) });
        if label_w + widths.iter().map(|w| w + GAP).sum::<usize>() <= width {
            // What is left spreads between the columns, and its rest goes to the label: the figures reach the right edge.
            let spare = width - label_w - widths.iter().map(|w| w + GAP).sum::<usize>();
            let (gap, label_w) = (GAP + spare / COLUMNS.len(), label_w + spare % COLUMNS.len());
            let pad = |text: &str, w: usize| " ".repeat(w.saturating_sub(cells(text)));
            let mut head = format!("{}{}", card.what, pad(card.what, label_w));
            for (c, w) in COLUMNS.iter().zip(&widths) { head.push_str(&format!("{}{}", pad(c.head, w + gap), c.head)); }
            put(vec![Span::styled(head, muted)]);
            for (g, row) in groups.iter().zip(&figures) {
                let mut spans = vec![Span::styled(format!("{}{}", g.label, pad(&g.label, label_w)), base().fg(TEXT).add_modifier(Modifier::BOLD))];
                for (cell, w) in row.iter().zip(&widths) {
                    spans.push(Span::styled(pad(&cell.0, w + gap), base()));
                    spans.push(figure(cell));
                }
                put(spans);
            }
        } else {
            for (g, row) in groups.iter().zip(&figures) {
                for l in last::wrap(&g.label, width) { put(vec![Span::styled(l, base().fg(TEXT).add_modifier(Modifier::BOLD))]); }
                let room = width.saturating_sub(INDENT).max(1);
                // A figure never parts from its name, unless the chat is narrower than the two.
                let mut row_lines = vec![String::new()];
                for part in COLUMNS.iter().zip(row).filter(|(_, (text, _))| text != "—").map(|(c, (text, _))| format!("{} {text}", c.in_words)) {
                    let line = row_lines.last_mut().expect("never empty");
                    if line.is_empty() { *line = part; }
                    else if cells(line) + cells(&part) + 3 <= room { line.push_str(" · "); line.push_str(&part); }
                    else { row_lines.push(part); }
                }
                for l in row_lines.iter().flat_map(|l| last::wrap(l, room)) {
                    put(vec![Span::styled(" ".repeat(INDENT), base()), Span::styled(l, base().fg(TEXT))]);
                }
            }
        }
    }
    let mut notes = vec!["Valor mediano por respuesta; en un agente incluye sus herramientas y su primera es el primer bloque completo. Formato: títulos, listas, código y tablas."];
    if card.groups.iter().any(|g| g.cost_micro_usd.is_some() && !g.charged) { notes.push("≈ equivale a la tarifa pública de la API: no es un cobro."); }
    if starred { notes.push("★ el menor de su columna, entre los que tienen al menos 3 respuestas correctas."); }
    for note in notes { for l in last::wrap(note, width) { put(vec![Span::styled(l, muted)]); } }
    lines
}

impl BenchmarkCard {
    /// Names come from what a program reported: one line, without control characters, of a bounded length.
    pub(in crate::tui) fn sanitize(mut self) -> Self {
        self.title = crate::assistant::clean(&self.title, 200);
        for g in &mut self.groups { g.label = crate::assistant::clean(&g.label, MAX_LABEL); }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(label: &str, ok: u64, total: u64, charged: bool) -> Group {
        Group { origin: Origin::Agent, label: label.into(), ok, errors: 1, cancelled: 0, first_ms: Some(1_200), total_ms: Some(total), tools: Some(3), input: Some(18_200),
            output: Some(640), cache_percent: Some(74), cost_micro_usd: Some(20_000), charged, words: Some(180), elements: Some(6) }
    }

    fn text(card: &BenchmarkCard, width: usize) -> Vec<String> {
        render(card, width).iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>()).collect()
    }

    fn card(groups: Vec<Group>) -> BenchmarkCard { BenchmarkCard { title: "Benchmarks por modelo".into(), what: "modelo", groups } }

    #[test]
    fn a_wide_chat_shows_one_aligned_table_up_to_its_right_edge() {
        let lines = text(&card(vec![group("claude-opus-5-5", 5, 8_400, false), group("gpt-6.2-sol", 4, 90_000, false)]), 140);
        let head = lines.iter().position(|l| l.contains("respuestas") && l.contains("formato")).unwrap();
        for l in &lines[head..head + 3] { assert_eq!(cells(l), cells(&lines[head]), "{l:?}"); }
        assert_eq!(cells(&lines[head]), 140 + 1, "margin and the whole width");
        for shown in ["claude-opus-5-5", "★ 8.4s", "≈ $0.0200", "18.2k", "74%", "180"] { assert!(lines[head + 1].contains(shown), "{shown}: {lines:?}"); }
        assert!(lines[head + 2].contains("1m 30s") && !lines[head + 2].contains("★ 1m"), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("no es un cobro")));
    }

    #[test]
    fn a_narrow_chat_gives_each_group_its_own_lines_and_never_overflows() {
        for width in [1, 12, 40, 80] {
            let lines = render(&card(vec![group("claude-opus-5-5", 5, 8_400, false), group("un-modelo-con-un-nombre-larguisimo", 4, 90_000, true)]), width);
            for l in &lines { assert!(width < 12 || l.width() <= width + 1, "{width}: {l:?}"); }
        }
        let lines = text(&card(vec![group("claude-opus-5-5", 5, 8_400, false)]), 60).join("\n");
        assert!(lines.contains("total 8.4s") && lines.contains("coste ≈ $0.0200"), "{lines}");
    }

    #[test]
    fn what_nobody_reported_is_a_dash_and_a_charge_has_no_equivalence_mark() {
        let unknown = Group { first_ms: None, cache_percent: None, ..group("m", 5, 100, true) };
        let lines = text(&card(vec![unknown]), 140).join("\n");
        assert!(lines.contains('—') && lines.contains("$0.0200") && !lines.contains('≈'), "{lines}");
        assert!(!lines.contains('★'), "nothing to compare with: {lines}");
        let few = text(&card(vec![group("a", 2, 100, true), group("b", 5, 200, true)]), 140).join("\n");
        assert!(!few.contains('★'), "two answers are too few to win: {few}");
    }
}
