//! Compact mission timeline. Its minute/second bucket is part of the layout key.
//!
//! Three rows (chat-mejoras S6): who it is, its state as a pill and its age; the program with its mascot, the model and
//! the effort; and what is known of its work. Everything the card does not know is said once, in one quiet sentence at
//! the end of the last row, never as a «sin datos» beside every label. A row that does not fit breaks between its
//! parts, each wrapped on rows of its own. While its agent works, one more row under the first says what it is at now,
//! or did last, in words: it changes all the time, so it is cut and never wrapped, and the card keeps its height.
use super::{base, cells, effort_words, last, margin, theme, tool_cell_clip, tool_ui_text};
use crate::aether::agents::{is_edit, is_shell, launches_subagent};
use crate::aether::mission_card::{Doing, MissionCard, Phase};
use crate::assistant::actions::launch::ULTRACODE;
use crate::assistant::classify_file_tool;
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

/// A time in its biggest whole unit.
fn span(secs: u64) -> String {
    if secs < 60 { format!("{secs} s") } else if secs < 3600 { format!("{} min", secs / 60) } else { format!("{} h", secs / 3600) }
}

/// The part of a command that says what it does: not the folder it goes to first.
fn command(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix("cd ").and_then(|rest| rest.split_once("&&").or_else(|| rest.split_once(';')))
        .map(|(_, then)| then.trim()).filter(|then| !then.is_empty()).unwrap_or(text)
}

/// How a call of an agent is said: its verb, while it runs and once it is over, and what it is about, `on` when capture
/// kept it. The names are the ones the programs give their tools; one this does not know is said as it is.
fn deed(tool: &str, on: Option<&str>) -> ([&'static str; 2], String) {
    // «mcp__server__tool», «server:tool».
    let own = tool.rsplit("__").next().unwrap_or(tool).rsplit([':', '.', '/']).next().unwrap_or(tool);
    let plain: String = own.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase();
    let files = classify_file_tool(own);
    let file = |about: &str| on.map_or_else(|| about.to_owned(), |path| last::named(path).name);
    match plain.as_str() {
        _ if crate::model::asks_with_tool(own) => (["te hace", "te hizo"], "una pregunta".to_owned()),
        "wait" | "waitagent" => (["espera", "esperó"], "a sus subagentes".to_owned()),
        "spawnagent" => (["delega", "delegó"], "en un subagente".to_owned()),
        _ if launches_subagent(own) => (["delega", "delegó"], "en un subagente".to_owned()),
        "bashoutput" | "taskoutput" | "commandstatus" | "writestdin" => (["sigue", "siguió"], "un comando en marcha".to_owned()),
        "webfetch" | "fetch" | "fetchurl" | "readurlcontent" => {
            let host = on.map(|url| url.split_once("://").map_or(url, |(_, rest)| rest)).and_then(|rest| rest.split(['/', '?', '#']).next());
            (["lee", "leyó"], host.unwrap_or("una página web").to_owned())
        }
        "websearch" | "searchweb" | "googlewebsearch" => {
            (["busca", "buscó"], on.map_or_else(|| "en la web".to_owned(), |query| format!("en la web «{query}»")))
        }
        // A program may tell the folder it looks in and not what it looks for: neither is taken for the other.
        "grep" | "glob" | "search" | "find" | "findbyname" | "grepsearch" | "codesearch" | "codebasesearch" | "searchfiles" | "searchfilecontent" => {
            (["busca", "buscó"], on.map_or_else(|| "en el código".to_owned(), |what| format!("en el código: {what}")))
        }
        "ls" | "list" | "listdir" | "listdirectory" | "listfiles" => (["mira", "miró"], file("una carpeta")),
        "viewimage" => (["mira", "miró"], file("una imagen")),
        "todowrite" | "todoread" | "updateplan" | "taskcreate" | "taskupdate" | "tasklist" | "taskget" => (["ordena", "ordenó"], "sus tareas".to_owned()),
        "skill" => (["consulta", "consultó"], "una de sus guías".to_owned()),
        _ if is_shell(own) => (["ejecuta", "ejecutó"], on.map_or("un comando", command).to_owned()),
        _ if is_edit(own) || files == Some("modified") => (["edita", "editó"], file("un archivo")),
        _ if files == Some("read") || matches!(plain.as_str(), "view" | "cat") => (["lee", "leyó"], file("un archivo")),
        _ => (["usa", "usó"], own.to_owned()),
    }
}

impl Doing {
    /// What the agent is at and, apart, how it went and how long ago, which is never cut.
    fn said(&self, program: &str, at_ms: u64) -> (String, String) {
        let call = match self {
            Doing::Opening => return (format!("Abriendo {program}; le escribo la tarea cuando esté listo"), String::new()),
            // Not that it was sent, nor that an action comes: a program may refuse the Enter, and another never tells its calls.
            Doing::Given => return ("Le escribí la tarea en su terminal".to_owned(), String::new()),
            Doing::Asks => return ("Pide tu permiso en su terminal".to_owned(), String::new()),
            Doing::Call(call) => call,
        };
        let ([now, done], on) = deed(&call.tool, call.on.as_deref());
        let words = format!("{} {on}", if call.over { done } else { now });
        let words = match call.by.as_deref() {
            Some("") => format!("Un subagente suyo {words}"),
            Some(role) => format!("Su subagente {role} {words}"),
            None => words[..1].to_uppercase() + &words[1..],
        };
        let went = if call.failed { " · falló" } else { "" };
        let time = match (at_ms.saturating_sub(call.ts) / 1_000, call.over) {
            (0, _) => String::new(),
            (secs, true) => format!(" · hace {}", span(secs)),
            (secs, false) => format!("  {}", span(secs)),
        };
        (words, format!("{went}{time}"))
    }
}

impl MissionCard {
    /// `effort` in words. A session started with ultracode reports `xhigh`, the level it runs at, so the card also says
    /// that the mode was asked for.
    fn effort_said(&self, effort: Option<&str>) -> Option<String> {
        let effort = effort?;
        let asked = effort == "xhigh" && self.chosen_effort.as_deref() == Some(ULTRACODE);
        Some(format!("{}{}", effort_words(effort), if asked { " (ultracode pedido)" } else { "" }))
    }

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
        let age = span(self.age_at_ms.saturating_sub(self.started_ms) / 1_000);
        rows.row(vec![
            (none(), vec![Span::styled(format!("✦ {}", self.name), ink(theme::LAVENDER).add_modifier(Modifier::BOLD))]),
            (said("  ", base()), vec![state, Span::styled(format!("  hace {age}"), ink(theme::MUTED))]),
        ]);
        // While it waits for the user its open call is what it asks about, not what it does.
        if let Some(doing) = self.doing.as_ref().filter(|_| !self.waiting) {
            let (words, rest) = doing.said(&self.program, self.age_at_ms);
            let words = tool_cell_clip(&words, rows.width.saturating_sub(2 + cells(&rest)));
            let tone = match doing {
                Doing::Asks => theme::AMBER,
                Doing::Call(call) if !call.over => theme::TEXT,
                _ => theme::NEUTRAL,
            };
            rows.put(vec![said("  ", base()), said(&words, ink(tone)), said(&rest, ink(theme::MUTED))]);
        }
        // With what: the program under its mascot, then the model and the effort it runs with, or the ones chosen for
        // it while none was observed.
        let observed = self.observed_model.is_some() || self.observed_effort.is_some();
        let (model, effort) = if observed { (&self.observed_model, &self.observed_effort) } else { (&self.chosen_model, &self.chosen_effort) };
        let key = self.program.split_whitespace().next().unwrap_or_default().to_lowercase();
        let mut with = vec![Span::styled(format!("{} ", theme::identity(&key).icon), ink(theme::identity_ink(&key))), said(&self.program, ink(theme::TEXT))];
        for known in [model.as_deref(), self.effort_said(effort.as_deref()).as_deref()].into_iter().flatten() {
            with.extend([said(" · ", ink(theme::FAINT)), said(known, ink(theme::NEUTRAL))]);
        }
        let mut groups = vec![(none(), with)];
        if let Some(mode) = self.chosen_mode {
            groups.push((said(" · ", ink(theme::FAINT)), vec![said(&format!("/{} solicitado", mode.as_str()), ink(theme::NEUTRAL))]));
        }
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
        let mode = self.chosen_mode.map(|m| format!("/{} solicitado", m.as_str()));
        let mut with = [Some(self.program.as_str()), mode.as_deref(), model.as_deref(), self.effort_said(effort.as_deref()).as_deref()].into_iter().flatten().collect::<Vec<_>>().join(", ");
        if !observed && (model.is_some() || effort.is_some()) { with.push_str(" (sin confirmar)"); }
        let none = || Span::styled("", ink(theme::TEXT));
        lines.push(row(blank(), Span::styled(clip(&with, room), ink(theme::MUTED)), none()));
        if let Some(doing) = self.doing.as_ref().filter(|_| !self.waiting) {
            let (words, rest) = doing.said(&self.program, self.age_at_ms);
            let rest = clip(&rest, room);
            let tone = match doing {
                Doing::Asks => theme::AMBER,
                Doing::Call(call) if !call.over => theme::TEXT,
                _ => theme::NEUTRAL,
            };
            lines.push(row(blank(), Span::styled(clip(&words, room.saturating_sub(cells(&rest))), ink(tone)), Span::styled(rest, ink(theme::MUTED))));
        }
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
    use crate::aether::{mission_card::AgentCall, AetherEvent};

    /// What two launches of one message really leave between their cards: how the first went, the call of the second, which
    /// was never asked, and the terminal it opened. The terminal of an agent with no card keeps its row.
    #[test]
    fn missions_started_with_one_choice_stand_side_by_side() {
        use crate::tui::interface::{self, Interface};
        let mission = |n: usize| MissionCard { id: format!("m-{n}"), hosted: format!("terminal-{n}"), name: format!("tarea {n}"), ..at_work(Doing::Given) };
        let drawn = |alone: bool| {
            let mut log = super::super::Log::default();
            log.complete_tool("term_spawn", true, Some("Codex"), None);
            assert!(log.apply_mission_card(mission(1), true));
            log.complete_tool("aether_dispatch_mission", true, None, None);
            if alone { log.complete_tool("term_spawn", true, Some("Codex"), None); }
            log.wait_tool("dispatch_mission", "esperando tu elección", Some("proj"));
            log.complete_tool("term_spawn", true, Some("Codex"), None);
            assert!(log.apply_mission_card(mission(2), true));
            log.complete_tool("aether_dispatch_mission", true, None, None);
            interface::set(Interface::Horizon);
            let lines = super::super::laid_out(&log, 160).0;
            interface::set(Interface::Classic);
            lines.iter().map(|line| line.to_string()).collect::<Vec<_>>()
        };
        let rows = drawn(false);
        assert!(rows.iter().any(|row| row.contains("tarea 1") && row.contains("tarea 2")), "{rows:#?}");
        assert!(!rows.join("\n").contains("Esperando tu elección"), "{rows:#?}");
        let rows = drawn(true);
        assert!(!rows.iter().any(|row| row.contains("tarea 1") && row.contains("tarea 2")), "{rows:#?}");
    }

    /// A card whose agent has worked for a minute, and is at `doing` since 4 s.
    fn at_work(doing: Doing) -> MissionCard {
        MissionCard { id: "m-9".into(), hosted: "terminal-9".into(), branch: None, clean: None, name: "menu".into(), program: "Claude Code".into(), chosen_model: None, chosen_effort: None, chosen_mode: None, observed_model: Some("claude-opus-5-5".into()), observed_effort: None, phase: Phase::Working, started_ms: 1_000, age_at_ms: 65_000, files: None, waiting: false, subagents: Some(1), commits: None, warning: None, doing: Some(doing) }
    }

    #[test]
    fn requested_modes_stay_visible_even_when_the_agent_reports_only_a_model() {
        use aether_run::agent::LaunchMode;
        for mode in [LaunchMode::Swarm, LaunchMode::Ultracode] {
            let card = MissionCard { chosen_mode: Some(mode), ..at_work(Doing::Given) };
            for rows in [card.lines(120), card.plate(120, 1)] {
                let text = rows.iter().map(|row| row.to_string()).collect::<Vec<_>>().join("\n");
                assert!(text.contains(&format!("/{} solicitado", mode.as_str())), "{text}");
            }
        }
    }

    #[test]
    fn a_card_started_with_ultracode_says_the_level_it_runs_at_and_that_the_mode_was_asked_for() {
        let card = |chosen: &str, observed: Option<&str>| MissionCard {
            chosen_model: Some("claude-opus-5-5".into()), chosen_effort: Some(chosen.into()),
            observed_model: observed.map(|_| "claude-opus-5-5".into()), observed_effort: observed.map(str::to_owned), ..at_work(Doing::Given)
        };
        let both = |card: MissionCard| [card.lines(120), card.plate(120, 1)].map(|rows| rows.iter().map(|row| row.to_string()).collect::<Vec<_>>().join("\n"));
        for text in both(card("ultracode", Some("xhigh"))) { assert!(text.contains("muy alto (ultracode pedido)"), "{text}"); }
        // Nothing observed yet: what was chosen, as it is called.
        for text in both(card("ultracode", None)) { assert!(text.contains("ultracode") && !text.contains("ultracode pedido"), "{text}"); }
        // The mode is only said where it was chosen and its own level runs.
        for text in both(card("xhigh", Some("xhigh"))).into_iter().chain(both(card("ultracode", Some("high")))) { assert!(!text.contains("ultracode"), "{text}"); }
    }

    fn call(by: Option<&str>, tool: &str, on: Option<&str>) -> AgentCall {
        AgentCall { by: by.map(str::to_owned), tool: tool.into(), on: on.map(str::to_owned), ts: 61_000, over: false, failed: false }
    }

    /// 2026-12-26: «quiero que […] el agente vaya mostrando un poco su proceso»: also the agent AETHER sent off.
    #[test]
    fn a_card_says_what_its_agent_is_at_in_words() {
        let said = |doing: Doing| {
            let lines = at_work(doing).lines(100);
            assert_eq!(lines.len(), 4, "one row more than the card has: {lines:?}");
            lines[1].to_string().split_once("▌   ").expect("it is under the name").1.to_owned()
        };
        assert_eq!(said(Doing::Opening), "Abriendo Claude Code; le escribo la tarea cuando esté listo");
        assert_eq!(said(Doing::Given), "Le escribí la tarea en su terminal");
        assert_eq!(said(Doing::Asks), "Pide tu permiso en su terminal");
        for (by, tool, on, words) in [
            (None, "Bash", Some("cd C:/w/radar && cargo test --lib"), "Ejecuta cargo test --lib  4 s"),
            (None, "exec_command", None, "Ejecuta un comando  4 s"),
            (None, "Edit", Some("C:\\w\\radar\\src\\lib.rs (+3/-1)"), "Edita lib.rs  4 s"),
            (None, "write_to_file", Some("src/menu.rs"), "Edita menu.rs  4 s"),
            (None, "Read", Some("src/lib.rs"), "Lee lib.rs  4 s"),
            (None, "Grep", Some("launch_selection"), "Busca en el código: launch_selection  4 s"),
            (None, "Glob", None, "Busca en el código  4 s"),
            (None, "WebFetch", Some("https://docs.rs/ratatui?q=1"), "Lee docs.rs  4 s"),
            (None, "WebSearch", Some("ratatui 0.30"), "Busca en la web «ratatui 0.30»  4 s"),
            (None, "TodoWrite", None, "Ordena sus tareas  4 s"),
            (None, "AskUserQuestion", None, "Te hace una pregunta  4 s"),
            (None, "Task", None, "Delega en un subagente  4 s"),
            (None, "mcp__codegraph__codegraph_explore", None, "Usa codegraph_explore  4 s"),
            (Some("Explore"), "Grep", Some("menu"), "Su subagente Explore busca en el código: menu  4 s"),
            (Some(""), "Read", Some("src/a.rs"), "Un subagente suyo lee a.rs  4 s"),
        ] {
            assert_eq!(said(Doing::Call(call(by, tool, on))), words);
        }
        let ran = AgentCall { over: true, ..call(None, "Bash", Some("cargo test")) };
        assert_eq!(said(Doing::Call(ran.clone())), "Ejecutó cargo test · hace 4 s");
        assert_eq!(said(Doing::Call(AgentCall { failed: true, ..ran })), "Ejecutó cargo test · falló · hace 4 s");
    }

    #[test]
    fn what_an_agent_is_at_takes_one_row_and_keeps_its_time() {
        let long = Doing::Call(call(None, "Bash", Some("cargo test --manifest-path src-tauri/Cargo.toml --lib tui::chat::mission_card")));
        for width in [40, 60, 100] {
            let row = at_work(long.clone()).lines(width)[1].clone();
            assert!(row.width() <= width + super::super::MARGIN, "{width}: {row}");
            assert!(row.to_string().ends_with("  4 s") && row.to_string().contains("Ejecuta cargo"), "{width}: {row}");
        }
        assert!(at_work(long.clone()).lines(40)[1].to_string().contains('…'));
        // At a question its open call is what it asks about: it is not said as done.
        let asks = MissionCard { waiting: true, ..at_work(long) };
        assert!(asks.lines(100).iter().all(|row| !row.to_string().contains("cargo")));
    }

    /// The agent's age and its call's go each by its own clock: neither goes back when the other changes its unit.
    #[test]
    fn the_time_of_a_call_has_a_clock_of_its_own() {
        let mut log = super::super::Log::default();
        assert!(log.apply_mission_card(at_work(Doing::Call(call(None, "Bash", Some("cargo test")))), true));
        let shown = |log: &super::super::Log| log.entries().find_map(|e| match e {
            super::super::Entry::MissionCard(card) => Some((card.age_at_ms, card.lines(100)[0].to_string(), card.lines(100)[1].to_string())),
            _ => None,
        }).unwrap();
        for (now, age, runs) in [
            (66_900, "hace 1 min", "cargo test  5 s"), (120_400, "hace 1 min", "cargo test  59 s"),
            (121_100, "hace 2 min", "cargo test  1 min"), (180_900, "hace 2 min", "cargo test  1 min"), (181_000, "hace 3 min", "cargo test  2 min"),
        ] {
            log.refresh_mission_age(now);
            let (_, first, second) = shown(&log);
            assert!(first.ends_with(age) && second.ends_with(runs), "{now}: {first} / {second}");
        }
        assert!(!log.refresh_mission_age(181_900), "nothing it says changed");
        // The watch does not keep that clock: the same card again changes nothing, and a new call does not reset the age.
        let at = shown(&log).0;
        assert!(!log.apply_mission_card(at_work(Doing::Call(call(None, "Bash", Some("cargo test")))), false));
        assert!(log.apply_mission_card(at_work(Doing::Call(AgentCall { ts: 181_500, ..call(None, "Read", Some("src/lib.rs")) })), false));
        assert_eq!(shown(&log).0, at);
        assert!(shown(&log).1.ends_with("hace 3 min") && shown(&log).2.ends_with("Lee lib.rs"), "{:?}", shown(&log));
    }

    /// The card of the designs: four rows on a plate, with a bar of its stages and nothing about what it does not know.
    #[test]
    fn the_plate_says_the_stage_of_the_mission_and_leaves_out_what_is_unknown() {
        let card = MissionCard { id: "mission-17".into(), hosted: "terminal-1".into(), branch: None, clean: None, name: "revisar transcripción".into(), program: "codex".into(), chosen_model: Some("gpt-6.3-astra".into()), chosen_effort: Some("ultra".into()), chosen_mode: None, observed_model: None, observed_effort: None, phase: Phase::Working, started_ms: 1_000, age_at_ms: 9_000, files: None, waiting: false, subagents: Some(1), commits: Some(2), warning: None, doing: None };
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

    #[test]
    fn the_design_plate_includes_observed_call_and_preserves_question_priority() {
        let card = at_work(Doing::Call(call(None, "Bash", Some("cargo test"))));
        let rows = card.plate(100, 1);
        assert!(rows.iter().any(|row| row.to_string().contains("Ejecuta cargo test")));
        let waiting = MissionCard { waiting: true, ..card };
        let rows = waiting.plate(100, 1);
        assert!(!rows.iter().any(|row| row.to_string().contains("cargo test")));
        assert_eq!(question_row(&rows), Some(3));
    }

    /// Missions launched one after another share the width of the conversation in a design, as many to a row as fit, and
    /// a click tells the question of one from its neighbour's.
    #[test]
    fn the_plates_of_missions_launched_together_stand_side_by_side() {
        use crate::tui::interface::{self, Interface};
        let mission = |n: usize, waiting: bool| MissionCard { id: format!("m-{n}"), hosted: format!("terminal-{n}"), branch: None, clean: None, name: format!("tarea {n}"), program: "codex".into(), chosen_model: None, chosen_effort: None, chosen_mode: None, observed_model: None, observed_effort: None, phase: Phase::Working, started_ms: 10, age_at_ms: 10, files: None, waiting, subagents: None, commits: None, warning: None, doing: None };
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
        let mission = |n: usize| MissionCard { id: format!("m-{n}"), hosted: format!("terminal-{n}"), branch: None, clean: None, name: format!("tarea {n}"), program: "codex".into(), chosen_model: None, chosen_effort: None, chosen_mode: None, observed_model: None, observed_effort: None, phase: Phase::Working, started_ms: 10, age_at_ms: 10, files: None, waiting: false, subagents: None, commits: None, warning: None, doing: None };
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
        let card = MissionCard { id: "mission-17".into(), hosted: "terminal-1".into(), branch: None, clean: None, name: "revisar transcripción".into(), program: "codex".into(), chosen_model: Some("gpt-6.3-astra".into()), chosen_effort: Some("ultra".into()), chosen_mode: None, observed_model: None, observed_effort: None, phase: Phase::Launched, started_ms: 1_000, age_at_ms: 9_000, files: None, waiting: false, subagents: None, commits: None, warning: None, doing: None };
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
        let card = MissionCard { id: "m-1".into(), hosted: "terminal-1".into(), branch: None, clean: None, name: "launch".into(), program: "codex".into(), chosen_model: None, chosen_effort: None, chosen_mode: None, observed_model: None, observed_effort: None, phase: Phase::Launched, started_ms: 10, age_at_ms: 10, files: None, waiting: false, subagents: None, commits: None, warning: None, doing: None };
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
