//! Compact mission timeline. Its minute/second bucket is part of the layout key.
//!
//! Three rows (chat-mejoras S6): who it is, its state as a pill and its age; the program with its mascot, the model and
//! the effort; and what is known of its work. Everything the card does not know is said once, in one quiet sentence at
//! the end of the last row, never as a «sin datos» beside every label. A row that does not fit breaks between its
//! parts, each wrapped on rows of its own.
use super::{base, effort_words, last, margin, theme, tool_ui_text};
use crate::aether::mission_card::{MissionCard, Phase};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

const VIEW_QUESTION: &str = "◆ Ver pregunta · ! Bandeja";

/// Find the painted link, never a matching sentence in an ordinary chat message.
pub(super) fn question_row(lines: &[Line<'_>]) -> Option<usize> {
    lines.iter().position(|line| line.spans.iter().any(|span| {
        span.style.fg == Some(theme::AMBER) && span.content.starts_with("◆ Ver pregunta")
    }))
}

/// The rows of a card under its bar, `width` cells of text each.
struct Rows {
    width: usize,
    lines: Vec<Line<'static>>,
}

impl Rows {
    fn put(&mut self, parts: Vec<Span<'static>>) {
        self.lines.push(Line::from([margin(), Span::styled("▌ ", base().fg(theme::LAVENDER))].into_iter().chain(parts).collect::<Vec<_>>()));
    }

    fn fits(&self, parts: &[Span<'static>]) -> bool {
        parts.iter().map(Span::width).sum::<usize>() <= self.width
    }

    /// The groups on one row, each after its lead, when they fit; else each group on rows of its own without its lead,
    /// whole when it fits and its words wrapped in the tone of its first when it does not.
    fn row(&mut self, groups: Vec<(Span<'static>, Vec<Span<'static>>)>) {
        let whole: Vec<Span<'static>> = groups.iter().flat_map(|(lead, parts)| std::iter::once(lead.clone()).chain(parts.iter().cloned())).collect();
        if self.fits(&whole) { return self.put(whole); }
        for (_, parts) in groups {
            if self.fits(&parts) {
                self.put(parts);
                continue;
            }
            let text: String = parts.iter().map(|part| part.content.as_ref()).collect();
            let style = parts.iter().find(|part| !part.content.trim().is_empty()).map_or_else(base, |part| part.style);
            for line in last::wrap(text.trim(), self.width) { self.put(vec![Span::styled(line, style)]); }
        }
    }
}

/// «a, b ni c»: the things a card has no data of, in one breath.
fn neither(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} ni {last}", rest.join(", ")),
    }
}

impl MissionCard {
    pub(super) fn lines(&self, inner: usize) -> Vec<Line<'static>> {
        let mut rows = Rows { width: inner.saturating_sub(2).max(1), lines: Vec::new() };
        let ink = |color| base().fg(color);
        let said = |text: &str, style: Style| Span::styled(text.to_owned(), style);
        let none = || Span::raw("");
        // Who, its state and how long ago the card read it. A phase is an observation, not evidence that every earlier
        // phase ran.
        let state = if self.waiting {
            Span::styled(VIEW_QUESTION, ink(theme::AMBER))
        } else {
            match self.phase {
                Phase::Launched => theme::pill("◉ lanzada", theme::CYAN),
                Phase::Started => theme::pill("◉ arrancó", theme::CYAN),
                Phase::Working => theme::pill("◉ trabajando", theme::CYAN),
                Phase::Verifying => theme::pill("◉ verificando", theme::CYAN),
                Phase::Ready => theme::pill("✓ lista", theme::EMERALD),
            }
        };
        let secs = self.age_at_ms.saturating_sub(self.started_ms) / 1_000;
        let age = if secs < 60 { format!("{secs} s") } else if secs < 3600 { format!("{} min", secs / 60) } else { format!("{} h", secs / 3600) };
        rows.row(vec![
            (none(), vec![Span::styled(format!("✦ {}", self.name), ink(theme::LAVENDER).add_modifier(Modifier::BOLD))]),
            (said("  ", base()), vec![state, Span::styled(format!("  hace {age}"), ink(theme::MUTED))]),
        ]);
        // With what: the program under its mascot, then the model and the effort it runs with, or the ones chosen for
        // it while none was observed.
        let observed = self.observed_model.is_some() || self.observed_effort.is_some();
        let (model, effort) = if observed { (&self.observed_model, &self.observed_effort) } else { (&self.chosen_model, &self.chosen_effort) };
        let key = self.program.split_whitespace().next().unwrap_or_default().to_lowercase();
        let mut with = vec![Span::styled(format!("{} ", theme::identity(&key).icon), ink(theme::identity_ink(&key))), said(&self.program, ink(theme::TEXT))];
        for known in [model.as_deref(), effort.as_deref().map(effort_words)].into_iter().flatten() {
            with.extend([said(" · ", ink(theme::FAINT)), said(known, ink(theme::NEUTRAL))]);
        }
        let mut groups = vec![(none(), with)];
        if !observed && (model.is_some() || effort.is_some()) {
            groups.push((said("  ", base()), vec![said("elegido, aún sin confirmar", ink(theme::MUTED))]));
        }
        rows.row(groups);
        // Its work: what was counted and, once, everything the card has no data of.
        let counts = [(self.subagents, "subagente"), (self.commits, "commit"), (self.files, "archivo")];
        let known: Vec<String> = counts.iter().filter_map(|(n, noun)| n.map(|n| if n == 1 { format!("1 {noun}") } else { format!("{n} {noun}s") })).collect();
        let unknown: Vec<&str> = [(model.is_none(), "modelo"), (effort.is_none(), "esfuerzo"), (self.subagents.is_none(), "subagentes"), (self.commits.is_none(), "commits"), (self.files.is_none(), "archivos")]
            .into_iter().filter_map(|(missing, word)| missing.then_some(word)).collect();
        let mut groups = Vec::new();
        if !known.is_empty() { groups.push((said("  ", base()), vec![said(&known.join(" · "), ink(theme::NEUTRAL))])); }
        if !unknown.is_empty() {
            let lead = if known.is_empty() { said("  ", base()) } else { said(" · ", ink(theme::FAINT)) };
            groups.push((lead, vec![Span::styled(format!("{}sin datos de {}", if known.is_empty() { "aún " } else { "" }, neither(&unknown)), ink(theme::MUTED))]));
        }
        if !groups.is_empty() { rows.row(groups); }
        if let Some(warning) = &self.warning {
            for line in last::wrap(&tool_ui_text(warning, 240), rows.width) { rows.put(vec![Span::styled(line, ink(theme::AMBER))]); }
        }
        rows.lines
    }

    /// The card as the designs draw it: four rows on a plate, under the words of the answer. Its icon, its name and how
    /// far it has come; what it does; what does it; and a bar of the stages behind it. What the card does not know is
    /// left out, and a warning or a question it waits on has a row of its own over the bar. It takes its part of a row
    /// that `row` missions share (`beside`).
    pub(super) fn plate(&self, inner: usize, row: usize) -> Vec<Line<'static>> {
        let width = ((inner.saturating_sub(super::INDENT) + PLATE_GAP) / row.max(1)).saturating_sub(PLATE_GAP).clamp(1, PLATE);
        if width < 24 { return self.lines(inner); }
        let ink = |color| Style::new().fg(color).bg(theme::SURFACE);
        let room = width - 6;
        let key = self.program.split_whitespace().next().unwrap_or_default().to_lowercase();
        let tone = theme::identity_ink(&key);
        let ready = self.phase == Phase::Ready;
        let (stage, all) = (self.phase as usize + 1, Phase::Ready as usize + 1);
        // Every row is filled to the plate's edge.
        let row = |head: Span<'static>, left: Span<'static>, right: Span<'static>| {
            let used = 4 + left.width() + right.width() + 2;
            Line::from(vec![margin(), Span::styled(" ".repeat(super::INDENT), base()), Span::styled("  ", ink(theme::TEXT)), head,
                left, Span::styled(" ".repeat(width.saturating_sub(used)), ink(theme::TEXT)), right, Span::styled("  ", ink(theme::TEXT))])
        };
        let blank = || Span::styled("  ", ink(theme::TEXT));
        let clip = super::tool_cell_clip;
        let state = if ready { Span::styled("lista", ink(theme::EMERALD)) } else { Span::styled(format!("{stage} de {all}"), ink(theme::NEUTRAL)) };
        let mut lines = vec![row(
            Span::styled(format!("{} ", theme::identity(&key).icon), ink(tone)),
            Span::styled(clip(&self.name, room.saturating_sub(state.width() + 2)), ink(theme::TEXT).add_modifier(Modifier::BOLD)),
            state,
        )];
        // What it does, what was counted of it and how long ago it began.
        let secs = self.age_at_ms.saturating_sub(self.started_ms) / 1_000;
        let age = if secs < 60 { format!("hace {secs} s") } else if secs < 3600 { format!("hace {} min", secs / 60) } else { format!("hace {} h", secs / 3600) };
        let phase = match self.phase {
            Phase::Launched => "lanzada",
            Phase::Started => "arrancó",
            Phase::Working => "trabajando",
            Phase::Verifying => "verificando",
            Phase::Ready => "terminó",
        };
        let counts = [(self.subagents, "subagente"), (self.commits, "commit"), (self.files, "archivo")];
        let doing = std::iter::once(phase.to_owned()).chain(counts.iter().filter_map(|(n, noun)| n.filter(|n| *n > 0).map(|n| if n == 1 { format!("1 {noun}") } else { format!("{n} {noun}s") })))
            .collect::<Vec<_>>().join(", ");
        let age = Span::styled(age, ink(theme::MUTED));
        lines.push(row(blank(), Span::styled(clip(&doing, room.saturating_sub(age.width() + 2)), ink(theme::MUTED)), age));
        // With what. A model or an effort nobody confirmed says so.
        let observed = self.observed_model.is_some() || self.observed_effort.is_some();
        let (model, effort) = if observed { (&self.observed_model, &self.observed_effort) } else { (&self.chosen_model, &self.chosen_effort) };
        let mut with = [Some(self.program.as_str()), model.as_deref(), effort.as_deref().map(effort_words)].into_iter().flatten().collect::<Vec<_>>().join(", ");
        if !observed && (model.is_some() || effort.is_some()) { with.push_str(" (sin confirmar)"); }
        let none = || Span::styled("", ink(theme::TEXT));
        lines.push(row(blank(), Span::styled(clip(&with, room), ink(theme::MUTED)), none()));
        if self.waiting { lines.push(row(blank(), Span::styled(clip(VIEW_QUESTION, room), ink(theme::AMBER)), none())); }
        if let Some(warning) = &self.warning {
            for line in last::wrap(&tool_ui_text(warning, 240), room) { lines.push(row(blank(), Span::styled(line, ink(theme::AMBER)), none())); }
        }
        let bar = width - 4;
        let gone = if ready { bar } else { (bar * stage / all).max(1) };
        lines.push(Line::from(vec![margin(), Span::styled(" ".repeat(super::INDENT), base()), blank(),
            Span::styled("━".repeat(gone), ink(if ready { theme::EMERALD } else { tone })),
            Span::styled("━".repeat(bar - gone), ink(theme::BORDER)), blank()]));
        lines
    }
}

/// The widest a mission's plate is, the narrowest it is made to stand beside others, and the cells between two.
const PLATE: usize = 90;
const NARROWEST: usize = 40;
pub(super) const PLATE_GAP: usize = 2;

/// How many plates share a row of `room` cells.
pub(super) fn fit(room: usize) -> usize {
    ((room + PLATE_GAP) / (NARROWEST + PLATE_GAP)).max(1)
}

/// The rows of the plate `left` and, after it, of the ones already side by side in `right`. The first two spans of a row
/// are the margin and the indent of the answer (`plate`): the ones of `right` are the gap between them here.
pub(super) fn beside(left: Vec<Line<'static>>, right: Vec<Line<'static>>) -> Vec<Line<'static>> {
    let blank = |cells: usize| Span::styled(" ".repeat(cells), base());
    let width = left.first().map_or(0, Line::width);
    let rows = left.len().max(right.len());
    let (mut left, mut right) = (left.into_iter(), right.into_iter());
    (0..rows).map(|_| {
        let mut line = left.next().unwrap_or_else(|| Line::from(vec![margin(), blank(super::INDENT), blank(width.saturating_sub(super::MARGIN + super::INDENT))]));
        if let Some(other) = right.next() {
            line.spans.push(blank(PLATE_GAP));
            line.spans.extend(other.spans.into_iter().skip(2));
        }
        line
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aether::AetherEvent;
    /// The card of the designs: four rows on a plate, with a bar of its stages and nothing about what it does not know.
    #[test]
    fn the_plate_says_the_stage_of_the_mission_and_leaves_out_what_is_unknown() {
        let card = MissionCard { id: "mission-17".into(), hosted: "terminal-1".into(), branch: None, clean: None, name: "revisar transcripción".into(), program: "codex".into(), chosen_model: Some("gpt-6.3-astra".into()), chosen_effort: Some("ultra".into()), observed_model: None, observed_effort: None, phase: Phase::Working, started_ms: 1_000, age_at_ms: 9_000, files: None, waiting: false, subagents: Some(1), commits: Some(2), warning: None };
        let said = |lines: &[Line]| lines.iter().map(|line| line.to_string()).collect::<Vec<_>>();
        for inner in [30, 60, 200] {
            let lines = card.plate(inner, 1);
            let width = lines[0].width();
            assert_eq!(lines.len(), 4);
            assert!(lines.iter().all(|line| line.width() == width) && width <= (inner + super::super::MARGIN).min(PLATE + 3), "{inner}: {:#?}", said(&lines));
        }
        let rows = said(&card.plate(100, 1));
        assert!(rows[0].contains("revisar transcripción") && rows[0].trim_end().ends_with("3 de 5"), "{rows:#?}");
        assert!(rows[1].contains("trabajando, 1 subagente, 2 commits") && rows[1].trim_end().ends_with("hace 8 s"), "{rows:#?}");
        assert!(rows[2].contains("codex, gpt-6.3-astra, ultra (sin confirmar)"), "{rows:#?}");
        assert!(!rows.join("\n").contains("sin datos"), "{rows:#?}");
        // A question it waits on is found by its row, as in the other card.
        let waiting = MissionCard { waiting: true, ..card };
        assert_eq!(question_row(&waiting.plate(100, 1)), Some(3));
        let ready = MissionCard { waiting: false, phase: Phase::Ready, ..waiting };
        assert!(said(&ready.plate(100, 1))[0].trim_end().ends_with("lista"));
    }

    /// Missions launched one after another share the width of the conversation in a design, as many to a row as fit, and
    /// a click tells the question of one from its neighbour's.
    #[test]
    fn the_plates_of_missions_launched_together_stand_side_by_side() {
        use crate::tui::interface::{self, Interface};
        let mission = |n: usize, waiting: bool| MissionCard { id: format!("m-{n}"), hosted: format!("terminal-{n}"), branch: None, clean: None, name: format!("tarea {n}"), program: "codex".into(), chosen_model: None, chosen_effort: None, observed_model: None, observed_effort: None, phase: Phase::Working, started_ms: 10, age_at_ms: 10, files: None, waiting, subagents: None, commits: None, warning: None };
        let mut log = super::super::Log::default();
        for card in [mission(1, true), mission(2, false), mission(3, true)] { assert!(log.apply_mission_card(card, true)); }
        let drawn = |design, width| {
            interface::set(design);
            let (lines, noted) = super::super::laid_out(&log, width);
            interface::set(Interface::Classic);
            assert!(lines.iter().all(|line| line.width() <= width), "{width}: {lines:#?}");
            (lines.iter().map(|line| line.to_string()).collect::<Vec<_>>(), noted.mission_links)
        };
        let heads = |rows: &[String]| rows.iter().map(|row| row.matches("tarea").count()).filter(|n| *n > 0).collect::<Vec<_>>();
        let (rows, links) = drawn(Interface::Horizon, 160);
        assert_eq!(heads(&rows), [3], "{rows:#?}");
        assert!(rows[0].find("tarea 1") < rows[0].find("tarea 2") && rows[0].find("tarea 2") < rows[0].find("tarea 3"), "{rows:#?}");
        // Both questions are on the same row, each over the cells of its own plate.
        assert_eq!(links.len(), 2);
        let at = |index: usize| links.iter().find(|link| link.index == index).unwrap();
        assert_eq!(at(0).up, at(2).up);
        let said = &rows[rows.len() - 1 - at(0).up];
        let marks: Vec<usize> = said.chars().enumerate().filter(|(_, c)| *c == '◆').map(|(x, _)| x).collect();
        assert_eq!(marks.len(), 2, "{said}");
        assert!(at(0).cells.contains(&marks[0]) && !at(0).cells.contains(&marks[1]), "{links:?}");
        assert!(at(2).cells.contains(&marks[1]) && !at(2).cells.contains(&marks[0]), "{links:?}");
        // Two to a row, then the one left; one to a row where two do not fit; and the rail as it was.
        assert_eq!(heads(&drawn(Interface::Colony, 100).0), [2, 1]);
        assert_eq!(heads(&drawn(Interface::Orbit, 70).0), [1, 1, 1]);
        assert_eq!(heads(&drawn(Interface::Rail, 160).0), [1, 1, 1]);
    }

    /// Each launch leaves its call after its card. Between two missions it has no row in a design; any other call has.
    #[test]
    fn the_call_that_launched_a_mission_does_not_part_it_from_the_next() {
        use crate::aether::AetherEvent;
        use crate::tui::interface::{self, Interface};
        let mission = |n: usize| MissionCard { id: format!("m-{n}"), hosted: format!("terminal-{n}"), branch: None, clean: None, name: format!("tarea {n}"), program: "codex".into(), chosen_model: None, chosen_effort: None, observed_model: None, observed_effort: None, phase: Phase::Working, started_ms: 10, age_at_ms: 10, files: None, waiting: false, subagents: None, commits: None, warning: None };
        let heads = |design, between: &str, ok: bool| {
            let mut log = super::super::Log::default();
            for n in [1, 2] {
                assert!(log.apply_mission_card(mission(n), true));
                log.apply(&AetherEvent::Tool { tool: between.into(), ok, summary: String::new() });
            }
            interface::set(design);
            let lines = super::super::laid_out(&log, 160).0;
            interface::set(Interface::Classic);
            let rows: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
            let first = rows.iter().position(|row| row.contains("tarea 1")).unwrap();
            let second = rows.iter().position(|row| row.contains("tarea 2")).unwrap();
            // The rows with words after the plates: the call of the last one keeps its own.
            assert!(rows.iter().skip(second + 4).any(|row| !row.trim().is_empty()), "{rows:#?}");
            first == second
        };
        assert!(heads(Interface::Horizon, "dispatch_mission", true) && heads(Interface::Colony, "aether_dispatch_mission", true));
        assert!(!heads(Interface::Horizon, "dispatch_mission", false), "a launch that failed is told");
        assert!(!heads(Interface::Horizon, "read_file", true));
        assert!(!heads(Interface::Rail, "dispatch_mission", true));
    }

    #[test]
    fn renders_observed_mission_and_unknowns_without_inventing_progress() {
        let card = MissionCard { id: "mission-17".into(), hosted: "terminal-1".into(), branch: None, clean: None, name: "revisar transcripción".into(), program: "codex".into(), chosen_model: Some("gpt-6.3-astra".into()), chosen_effort: Some("ultra".into()), observed_model: None, observed_effort: None, phase: Phase::Launched, started_ms: 1_000, age_at_ms: 9_000, files: None, waiting: false, subagents: None, commits: None, warning: None };
        let lines = card.lines(48);
        assert!(lines.iter().all(|line| line.width() <= 48 + super::super::MARGIN));
        let text = lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(text.contains("revisar transcripción"));
        // chat-mejoras S6: three rows; the state is a pill beside the name, and what is unknown is said once.
        assert!(text.contains("⬡ codex · gpt-6.3-astra · ultra") && text.contains("elegido, aún sin confirmar"), "{text}");
        assert!(text.lines().next().unwrap().ends_with("✦ revisar transcripción   ◉ lanzada   hace 8 s"), "{text}");
        assert_eq!(text.matches("sin datos").count(), 1, "{text}");
        let wide = card.lines(120);
        assert_eq!(wide.len(), 3);
        assert!(wide[2].to_string().ends_with("▌   aún sin datos de subagentes, commits ni archivos"), "{}", wide[2]);
        assert!(text.contains("◉ lanzada"));
        for label in ["arrancó", "trabajando", "verificando", "lista"] { assert!(!text.contains(label)); }
        assert!(!text.contains("Ver pregunta"));
        assert!(text.contains("sin datos"));
        assert!(text.contains("hace 8 s"));
        assert!(!text.contains("● trabajando"));
        let waiting = MissionCard { waiting: true, files: Some(3), commits: Some(1), ..card };
        let panel = waiting.lines(64).iter().map(|row| row.to_string()).collect::<Vec<_>>().join("\n");
        assert!(panel.contains("Ver pregunta · ! Bandeja"));
        assert!(panel.contains("1 commit · 3 archivos · sin datos de subagentes") && panel.matches("sin datos").count() == 1, "{panel}");
        let bare = MissionCard { chosen_model: None, chosen_effort: None, ..waiting.clone() };
        let panel = bare.lines(120).iter().map(|row| row.to_string()).collect::<Vec<_>>().join("\n");
        assert!(panel.contains("⬡ codex\n") && panel.contains("sin datos de modelo, esfuerzo ni subagentes") && !panel.contains("elegido"), "{panel}");
        let mut log = super::super::Log::default();
        assert!(log.apply_mission_card(waiting.clone(), true));
        let (rows, noted) = super::super::laid_out(&log, 64);
        let row = rows.iter().position(|line| line.to_string().contains(VIEW_QUESTION)).unwrap();
        assert_eq!(noted.mission_links, [super::super::Link { up: rows.len() - row - 1, cells: 0..usize::MAX, index: 0 }]);
        assert!(log.apply_mission_card(MissionCard { waiting: false, ..waiting }, false));
        assert!(super::super::laid_out(&log, 64).1.mission_links.is_empty());
    }

    #[test]
    fn log_updates_only_the_exact_mission_id_and_keeps_unrelated_prose() {
        let card = MissionCard { id: "m-1".into(), hosted: "terminal-1".into(), branch: None, clean: None, name: "launch".into(), program: "codex".into(), chosen_model: None, chosen_effort: None, observed_model: None, observed_effort: None, phase: Phase::Launched, started_ms: 10, age_at_ms: 10, files: None, waiting: false, subagents: None, commits: None, warning: None };
        let mut log = super::super::Log::default();
        log.apply(&AetherEvent::Say { text: "La misión m-1 usa una ruta del usuario.".into(), is_final: true });
        log.apply_mission_card(card.clone(), true);
        log.expect_launch_echo("m-1", "Hecho. Creé el worktree cielo".into());
        log.apply(&AetherEvent::Say { text: "Hecho. Creé el worktree cielo".into(), is_final: true });
        assert_eq!(log.entries().count(), 2);
        let mut updated = card;
        updated.phase = Phase::Working;
        updated.subagents = Some(2);
        log.apply_mission_card(updated.clone(), false);
        assert_eq!(log.entries().filter(|e| matches!(e, super::super::Entry::MissionCard(_))).count(), 1);
        assert!(log.entries().any(|e| matches!(e, super::super::Entry::Aether { text, .. } if text.contains("ruta del usuario"))));
        assert!(log.entries().any(|e| matches!(e, super::super::Entry::MissionCard(c) if c.id == "m-1" && c.phase == Phase::Working && c.subagents == Some(2))));
        log.clear();
        assert!(!log.apply_mission_card(updated, false));
    }
}
