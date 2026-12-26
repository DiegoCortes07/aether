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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aether::{mission_card::AgentCall, AetherEvent};

    /// A card whose agent has worked for a minute, and is at `doing` since 4 s.
    fn at_work(doing: Doing) -> MissionCard {
        MissionCard { id: "m-9".into(), hosted: "terminal-9".into(), branch: None, clean: None, name: "menu".into(), program: "Claude Code".into(), chosen_model: None, chosen_effort: None, observed_model: Some("claude-opus-5-5".into()), observed_effort: None, phase: Phase::Working, started_ms: 1_000, age_at_ms: 65_000, files: None, waiting: false, subagents: Some(1), commits: None, warning: None, doing: Some(doing) }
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

    #[test]
    fn renders_observed_mission_and_unknowns_without_inventing_progress() {
        let card = MissionCard { id: "mission-17".into(), hosted: "terminal-1".into(), branch: None, clean: None, name: "revisar transcripción".into(), program: "codex".into(), chosen_model: Some("gpt-6.3-astra".into()), chosen_effort: Some("ultra".into()), observed_model: None, observed_effort: None, phase: Phase::Launched, started_ms: 1_000, age_at_ms: 9_000, files: None, waiting: false, subagents: None, commits: None, warning: None, doing: None };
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
        assert_eq!(noted.mission_links, [(rows.len() - row - 1, 0)]);
        assert!(log.apply_mission_card(MissionCard { waiting: false, ..waiting }, false));
        assert!(super::super::laid_out(&log, 64).1.mission_links.is_empty());
    }

    #[test]
    fn log_updates_only_the_exact_mission_id_and_keeps_unrelated_prose() {
        let card = MissionCard { id: "m-1".into(), hosted: "terminal-1".into(), branch: None, clean: None, name: "launch".into(), program: "codex".into(), chosen_model: None, chosen_effort: None, observed_model: None, observed_effort: None, phase: Phase::Launched, started_ms: 10, age_at_ms: 10, files: None, waiting: false, subagents: None, commits: None, warning: None, doing: None };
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
