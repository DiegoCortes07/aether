//! What an action Aether ran leaves in the conversation once it is over (docs/prototipos/trabajos-en-el-chat.html, version
//! A): a card when it was left running, with what came of it and the end of its output, or one quiet line when it was over
//! at once. While it runs it is not here but pinned over the composer (`dock`). All of it is what its own runner saw, never
//! the words of a model.
use super::{barred, base, cells, margin, spent, theme, tool_cell_clip, tool_ui_text, Color, Entry, Line, Log, Modifier, Span, Style};
use super::{ACTIVITY_CLOSED, ACTIVITY_OPEN, CODE, CODE_BG, DONE_TINT, MARGIN, MUTED, NIGHT, TEXT};
use crate::aether::activity::{Outcome, Phase, Update};
use std::time::Duration;

/// An action that takes less is over before anybody could look at it: it is never pinned, and it leaves no card.
pub(super) const SEEN: Duration = Duration::from_secs(3);
/// How the one who looks after a server says that it answers, before its address (`processes::serving`).
pub(super) const ANSWERS: &str = "ya responde en ";
/// The cells of the name of a fact.
const NAME: usize = 9;
/// The cells a title keeps before what goes at its right gives way.
const TITLE_LEAST: usize = 14;

/// Whether `tool` leaves things running on purpose: those are seen from their first moment.
pub(super) fn leaves_running(tool: &str) -> bool { matches!(tool, "project_process" | "cloud_machine" | "wait_for") }

/// Whether `job` is pinned in the dock from its first moment instead of waiting for `SEEN`:
/// tools that leave things running on purpose, plus any tracked process (`p1`, `p2`…) that already has a live job ID.
pub(super) fn pins_immediately(job: &Update) -> bool {
    leaves_running(job.tool) || !job.facts.job.is_empty()
}

/// How an action stands: its mark, its word and the ink of both.
pub(super) fn stands(job: &Update) -> (&'static str, &'static str, Color) {
    match job.phase {
        Phase::Preparing => ("○ ", "Preparando", theme::NEUTRAL),
        Phase::Waiting => ("◷ ", "En espera", theme::NEUTRAL),
        Phase::Running if !job.facts.ready.is_empty() => ("● ", "Responde", theme::EMERALD),
        Phase::Running => ("◐ ", "En marcha", theme::LAVENDER),
        Phase::Ended(Outcome::Succeeded) => ("✓ ", "Terminó bien", theme::EMERALD),
        Phase::Ended(Outcome::Failed) => ("✕ ", "Falló", theme::RUBY),
        Phase::Ended(Outcome::Cancelled) => ("■ ", "Detenido", theme::AMBER),
        Phase::Ended(Outcome::Unknown) => ("? ", "Sin confirmar", theme::AMBER),
    }
}

/// The texts of `job` as a terminal can show them.
pub(super) fn cleaned(mut job: Update) -> Update {
    job.label = tool_ui_text(&job.label, 144);
    job.detail = tool_ui_text(&job.detail, 128);
    for text in [&mut job.facts.job, &mut job.facts.place, &mut job.facts.ready] { *text = tool_ui_text(text, 128); }
    job.facts.reason = tool_ui_text(&job.facts.reason, 240);
    for line in job.actions.iter_mut().chain(job.facts.output.iter_mut()) { *line = tool_ui_text(line, 240); }
    job
}

/// What it does, without the place, which is said apart.
pub(super) fn title(job: &Update) -> &str {
    let place = job.facts.place.as_str();
    let bare = job.label.strip_suffix(place).filter(|_| !place.is_empty()).and_then(|label| label.strip_suffix(" · "));
    let label = bare.unwrap_or(job.label.as_str());
    if label.is_empty() { job.tool } else { label }
}

/// Where it ran and its name there: «PC · p1», «VM nube · 34fe1a70c292». Of what nobody lists, the tool that ran it.
fn whereabouts(job: &Update) -> String {
    let (place, name) = (job.facts.place.as_str(), job.facts.job.as_str());
    let run = job.detail.strip_prefix("Sesión ").map_or("", |rest| rest.split(" · ").next().unwrap_or_default());
    match (place, if name.is_empty() { run } else { name }) {
        ("", "") => job.tool.to_owned(),
        ("", name) | (name, "") => name.to_owned(),
        (place, name) => format!("{place} · {name}"),
    }
}

fn width(spans: &[Span<'_>]) -> usize { spans.iter().map(Span::width).sum() }

/// A row of `room` cells with `left` at one end and `right` at the other, which is left out when both do not fit.
pub(super) fn ends(mut left: Vec<Span<'static>>, right: Vec<Span<'static>>, on: Style, room: usize) -> Vec<Span<'static>> {
    let (used, more) = (width(&left), width(&right));
    if more > 0 && used + more + 2 <= room {
        left.push(Span::styled(" ".repeat(room - used - more), on));
        left.extend(right);
    }
    left
}

/// The first row of an action: its mark, its title and, at the right, the first of `rights` that leaves the title room.
pub(super) fn headed(job: &Update, style: Style, on: Style, rights: Vec<Vec<Span<'static>>>, room: usize) -> Vec<Span<'static>> {
    let (mark, _, ink) = stands(job);
    let title = title(job);
    let least = cells(title).min(TITLE_LEAST);
    let right = rights.into_iter().find(|right| cells(mark) + least + 2 + width(right) <= room).unwrap_or_default();
    let taken = cells(mark) + if right.is_empty() { 0 } else { width(&right) + 2 };
    let left = vec![
        Span::styled(mark, on.fg(ink).add_modifier(Modifier::BOLD)),
        Span::styled(tool_cell_clip(title, room.saturating_sub(taken)), style),
    ];
    ends(left, right, on, room)
}

/// Lines a program wrote, in `inner` cells behind a bar of `hue`. `failed`: the last one is the one that tells why.
pub(super) fn written(lines: &[String], hue: Color, failed: bool, inner: usize) -> Vec<Line<'static>> {
    let on = Style::new().fg(CODE).bg(CODE_BG);
    let rows: Vec<Vec<Span<'static>>> = lines.iter().enumerate().map(|(at, line)| {
        let warns = line.to_ascii_lowercase().starts_with("warning");
        let ink = if failed && at + 1 == lines.len() { theme::RUBY } else if warns { theme::AMBER } else { CODE };
        vec![Span::styled("    ", on), Span::styled(tool_cell_clip(line, inner.saturating_sub(7)), on.fg(ink))]
    }).collect();
    barred(rows, Span::styled("▌ ", on.fg(hue)), on, inner).collect()
}

/// An action that is over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) struct Row { job: Update }

impl Log {
    /// The action of `row` ended: it is the newest of the conversation.
    pub(super) fn receipt(&mut self, row: Row) {
        let known = self.entries.iter().any(|entry| matches!(entry, Entry::Receipt(old) if old.id() == row.id()));
        if !known { self.push_background(Entry::Receipt(row)); }
    }

    /// Whether `line` only says how a job ended («p1 · cargo build · falló…») and what it left is already on screen.
    pub(super) fn has_receipt_of(&self, line: &str) -> bool {
        let Some((id, _)) = line.split_once(" · ") else { return false };
        !id.is_empty() && !line.contains('\n')
            && self.entries.iter().any(|entry| matches!(entry, Entry::Receipt(row) if row.job.facts.job == id))
    }
}

impl Row {
    pub(super) fn of(job: Update) -> Self { Self { job: cleaned(job) } }

    pub(super) fn id(&self) -> u64 { self.job.id }

    fn took(&self) -> Duration { self.job.duration.unwrap_or_default() }

    /// Whether it is only one line: it was over at once.
    pub(super) fn is_quiet(&self) -> bool { !leaves_running(self.job.tool) && self.took() < SEEN }

    fn failed(&self) -> bool { self.job.phase == Phase::Ended(Outcome::Failed) }

    /// What it can show besides, and whether that is what it wrote or, of an agent, what it did.
    fn inside(&self) -> (&[String], bool) {
        let (output, actions) = (self.job.facts.output.as_slice(), self.job.actions.as_slice());
        if output.is_empty() { (actions, false) } else { (output, true) }
    }

    /// Whether a press opens or closes it.
    pub(super) fn folds(&self) -> bool { !self.inside().0.is_empty() }

    /// Whether what it has inside is on screen. The card of a failure shows it until the user closes it (`pressed`).
    fn opened(&self, pressed: bool) -> bool { self.folds() && (self.failed() && !self.is_quiet()) != pressed }

    /// What came of it, each thing under its name. Only what is known.
    fn facts(&self) -> Vec<(&'static str, String)> {
        let facts = &self.job.facts;
        let mut rows = Vec::new();
        if !facts.reason.is_empty() { rows.push(("Motivo", facts.reason.clone())); }
        if let Some(code) = facts.code.filter(|code| *code != 0) { rows.push(("Salida", format!("código {code}"))); }
        if let Some(address) = facts.ready.strip_prefix(ANSWERS) { rows.push(("Dirección", address.to_owned())); }
        rows
    }

    /// What its last row says of what is inside: how much there is, or what it is once it is open.
    fn invites(&self, open: bool) -> String {
        let (inside, wrote) = self.inside();
        let many = match (inside.len(), wrote) {
            (1, true) if self.job.facts.more => "última línea".to_owned(),
            (n, true) if self.job.facts.more => format!("últimas {n} líneas"),
            (1, true) => "1 línea".to_owned(),
            (n, true) => format!("{n} líneas"),
            (1, false) => "1 paso".to_owned(),
            (n, false) => format!("{n} pasos"),
        };
        match (open, wrote) {
            (true, true) => "Salida".to_owned(),
            (true, false) => "Lo que hizo".to_owned(),
            (false, true) => format!("Ver la salida · {many}"),
            (false, false) => format!("Ver lo que hizo · {many}"),
        }
    }

    pub(super) fn lines(&self, inner: usize, pressed: bool) -> Vec<Line<'static>> {
        let (mark, word, hue) = stands(&self.job);
        // No room for the names of its facts.
        if inner < 20 { return vec![Line::from(vec![margin(), Span::styled(tool_cell_clip(&format!("{mark}{}", title(&self.job)), inner), base().fg(hue))])]; }
        let open = self.opened(pressed);
        let inside = if open { written(self.inside().0, hue, self.failed(), inner) } else { Vec::new() };
        let mut lines = if self.is_quiet() { vec![self.line(inner, open)] } else { self.card(word, hue, inner, open) };
        lines.extend(inside);
        lines
    }

    fn line(&self, inner: usize, open: bool) -> Line<'static> {
        let muted = base().fg(MUTED);
        let time = spent(self.took().as_millis());
        let code = self.job.facts.code.filter(|code| *code != 0).map(|code| format!("código {code} · ")).unwrap_or_default();
        let fold = if !self.folds() { "" } else if open { " ▾" } else { " ▸" };
        let right = |text: String| vec![Span::styled(text, muted), Span::styled(fold, base().fg(theme::LAVENDER))];
        let rights = vec![right(format!("{code}{} · {time}", whereabouts(&self.job))), right(time.clone())];
        let mut row = vec![margin()];
        row.extend(headed(&self.job, base().fg(theme::NEUTRAL), base(), rights, inner));
        Line::from(row)
    }

    fn card(&self, word: &'static str, hue: Color, inner: usize, open: bool) -> Vec<Line<'static>> {
        let plate = Style::new().fg(TEXT).bg(theme::SURFACE);
        let band = plate.bg(theme::mix(NIGHT, hue, DONE_TINT));
        let bar = |on: Style| Span::styled("▌ ", on.fg(hue));
        // The bar, and a blank cell at the other end.
        let room = inner - 3;
        let (muted, loud) = (plate.fg(MUTED), |on: Style| on.fg(hue).add_modifier(Modifier::BOLD));
        let time = Span::styled(format!(" · {}", spent(self.took().as_millis())), band.fg(theme::NEUTRAL));
        let rights = vec![vec![Span::styled(word, loud(band)), time], vec![Span::styled(word, loud(band))]];
        let head = headed(&self.job, band.add_modifier(Modifier::BOLD), band, rights, room);
        let mut lines: Vec<Line<'static>> = barred(vec![head], bar(band), band, inner).collect();
        let mut rows: Vec<Vec<Span<'static>>> = self.facts().into_iter().enumerate().map(|(at, (name, value))| vec![
            Span::styled(format!("  {name:<NAME$} "), muted),
            Span::styled(tool_cell_clip(&value, room.saturating_sub(NAME + 3)), if at == 0 { loud(plate) } else { plate }),
        ]).collect();
        let place = whereabouts(&self.job);
        rows.push(if self.folds() {
            let left = vec![
                Span::styled("  ", plate),
                Span::styled(if open { ACTIVITY_OPEN } else { ACTIVITY_CLOSED }, plate.fg(theme::LAVENDER)),
                Span::styled(tool_cell_clip(&self.invites(open), room.saturating_sub(4)), plate.fg(theme::NEUTRAL)),
            ];
            ends(left, vec![Span::styled(place, muted)], plate, room)
        } else {
            vec![Span::styled("  ", plate), Span::styled(tool_cell_clip(&place, room - 2), muted)]
        });
        lines.extend(barred(rows, bar(plate), plate, inner));
        lines
    }

    /// The cells of its rows, which all open or close it.
    pub(super) fn presses(width: usize) -> (usize, usize) { (MARGIN, width.saturating_sub(2 * MARGIN)) }
}

pub(super) fn clock(seconds: u64) -> String {
    let minutes = seconds / 60;
    if minutes < 60 { format!("{minutes:02}:{:02}", seconds % 60) }
    else { format!("{}:{:02}:{:02}", minutes / 60, minutes % 60, seconds % 60) }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::aether::activity::Facts;
    use crate::aether::AetherEvent;
    use std::time::Instant;

    /// Something that runs on this PC, `job` in the list of jobs.
    pub(in crate::tui::chat) fn runs(id: u64, tool: &'static str, label: &str, job: &str) -> Update {
        Update {
            id, tool, label: label.into(), detail: format!("PC · {job} · PID 40"), phase: Phase::Running, since: Instant::now(),
            duration: None, actions: Vec::new(), facts: Facts { job: job.into(), place: "PC".into(), ..Facts::default() },
        }
    }

    /// The same once it is over.
    pub(in crate::tui::chat) fn over(job: Update, outcome: Outcome, ms: u64) -> Update {
        Update { phase: Phase::Ended(outcome), duration: Some(Duration::from_millis(ms)), ..job }
    }

    fn failed(tool: &'static str, ms: u64) -> Update {
        let job = over(runs(1, tool, "npm run build · tienda", "p2"), Outcome::Failed, ms);
        let output = ["> tsc", "warning: viejo", "error TS2322: no es un texto"].map(String::from).to_vec();
        Update { facts: Facts { code: Some(2), reason: "error TS2322: no es un texto".into(), output, ..job.facts }, ..job }
    }

    /// Each row with one blank cell wherever there are more.
    fn said(lines: &[Line<'_>]) -> Vec<String> {
        lines.iter().map(|line| line.to_string().split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    fn ink(lines: &[Line<'_>], text: &str) -> Option<Color> {
        lines.iter().flat_map(|line| &line.spans).find(|span| span.content.contains(text)).and_then(|span| span.style.fg)
    }

    #[test]
    fn a_failure_shows_why_and_the_end_of_its_output_without_being_asked() {
        let row = Row::of(failed("project_process", 46_000));
        let lines = row.lines(60, false);
        assert_eq!(said(&lines), [
            "▌ ✕ npm run build · tienda Falló · 46,0 s",
            "▌ Motivo error TS2322: no es un texto",
            "▌ Salida código 2",
            "▌ ▾ Salida PC · p2",
            "▌ > tsc",
            "▌ warning: viejo",
            "▌ error TS2322: no es un texto",
        ]);
        assert!(lines.iter().all(|line| line.width() == 61), "its margin and then one block: {lines:?}");
        assert_eq!((ink(&lines, "Falló"), ink(&lines, "> tsc"), ink(&lines, "warning")), (Some(theme::RUBY), Some(CODE), Some(theme::AMBER)));
        assert_eq!(lines.last().unwrap().spans[3].style.fg, Some(theme::RUBY), "the line that tells why");
        // The user closes it.
        assert_eq!(said(&row.lines(60, true))[3..], ["▌ ▸ Ver la salida · 3 líneas PC · p2"]);
    }

    #[test]
    fn a_good_end_is_closed_until_the_user_opens_it() {
        let job = over(runs(1, "project_process", "cargo build · aether", "p3"), Outcome::Succeeded, 252_000);
        let facts = Facts { code: Some(0), output: vec!["Finished".into()], more: true, ready: "ya responde en http://localhost:5173".into(), ..job.facts.clone() };
        let row = Row::of(Update { facts, ..job.clone() });
        assert_eq!(said(&row.lines(70, false)), [
            "▌ ✓ cargo build · aether Terminó bien · 4 min 12 s", "▌ Dirección http://localhost:5173", "▌ ▸ Ver la salida · última línea PC · p3",
        ]);
        assert_eq!(said(&row.lines(70, true))[2..], ["▌ ▾ Salida PC · p3", "▌ Finished"]);
        // It says nothing of what nobody saw.
        let bare = Row::of(job);
        assert!(!bare.folds());
        assert_eq!(said(&bare.lines(70, true)), ["▌ ✓ cargo build · aether Terminó bien · 4 min 12 s", "▌ PC · p3"]);
    }

    #[test]
    fn what_was_over_at_once_is_one_line_that_can_be_opened() {
        let row = Row::of(failed("run_operation", 325));
        assert_eq!(said(&row.lines(80, false)), ["✕ npm run build · tienda código 2 · PC · p2 · 325 ms ▸"]);
        assert_eq!(said(&row.lines(80, true)).len(), 4);
        assert!(Row::of(failed("run_operation", 3_000)).lines(80, false).len() > 4, "one that could be seen leaves its card");
        // A command of the program of a model has no name in the list of jobs.
        let shell = over(Update { facts: Facts::default(), detail: "PC".into(), ..runs(4, "Codex · shell", "git status --short", "") }, Outcome::Succeeded, 128);
        assert_eq!(said(&Row::of(shell).lines(80, false)), ["✓ git status --short Codex · shell · 128 ms"]);
    }

    #[test]
    fn a_job_of_the_cloud_says_its_machine_once_and_what_its_agent_did() {
        let job = over(runs(7, "cloud_machine", "Codex · VM nube", ""), Outcome::Succeeded, 60_000);
        let row = Row::of(Update { detail: "Sesión 34fe1a70c292".into(), actions: vec!["$ cargo test …".into()],
            facts: Facts { place: "VM nube".into(), ..Facts::default() }, ..job });
        assert_eq!(said(&row.lines(80, false)), ["▌ ✓ Codex Terminó bien · 1 min 00 s", "▌ ▸ Ver lo que hizo · 1 paso VM nube · 34fe1a70c292"]);
        assert_eq!(said(&row.lines(80, true))[1..], ["▌ ▾ Lo que hizo VM nube · 34fe1a70c292", "▌ $ cargo test …"]);
    }

    #[test]
    fn no_row_is_wider_than_its_place_and_no_control_gets_through() {
        for tool in ["project_process", "run_operation"] {
            let strange = Update { label: "Codex · 東京 \x1b[31mmuy\r\nlargo de verdad para una fila".into(), ..failed(tool, 325) };
            for (inner, pressed) in (0..=90).flat_map(|inner| [(inner, false), (inner, true)]) {
                let lines = Row::of(strange.clone()).lines(inner, pressed);
                assert!(lines.iter().all(|line| line.width() <= inner + 1), "{inner}: {lines:?}");
                assert!(!lines.iter().any(|line| line.to_string().chars().any(char::is_control)));
            }
        }
    }

    #[test]
    fn a_card_does_not_consume_a_streamed_answer_and_the_line_that_repeats_it_is_known() {
        let mut log = Log::default();
        log.apply(&AetherEvent::SayDelta { text: "Una ".into() });
        log.receipt(Row::of(failed("project_process", 9_000)));
        // The same end told twice is one card.
        log.receipt(Row::of(failed("project_process", 9_000)));
        log.apply(&AetherEvent::SayDelta { text: "respuesta".into() });
        assert_eq!(log.entries().count(), 2);
        assert!(matches!(log.entries().last(), Some(Entry::Aether { text, .. }) if text.contains("Una respuesta")));
        assert!(log.has_receipt_of("p2 · npm run build: terminó con código 2."));
        for other in ["p20 · otra cosa", "p2", "p2 · npm run build: falló.\n¿Sigo?", " · nada"] { assert!(!log.has_receipt_of(other), "{other}"); }
        log.clear();
        assert!(!log.has_receipt_of("p2 · npm run build: terminó con código 2."));
    }

    #[test]
    fn a_press_on_any_row_of_a_card_closes_it_and_another_opens_it() {
        let mut log = Log::default();
        log.receipt(Row::of(failed("project_process", 9_000)));
        let rows = |log: &Log| said(&super::super::window(log, 80, 20, 0)).into_iter().filter(|row| !row.is_empty()).count();
        assert_eq!((rows(&log), super::super::user_fold_spots(&log, 80).len()), (7, 7));
        assert!(log.toggle_user_fold(0));
        assert_eq!((rows(&log), super::super::user_fold_spots(&log, 80).len()), (4, 4));
        assert!(log.toggle_user_fold(0));
        assert_eq!(rows(&log), 7);
    }

    #[test]
    fn tracked_processes_pin_immediately_while_short_finished_runs_stay_one_line() {
        assert!(pins_immediately(&runs(1, "run_operation", "cargo build · aether", "p1")));
        assert!(pins_immediately(&runs(2, "run_command", "verify.quick · aether", "p2")));
        assert!(pins_immediately(&runs(3, "project_process", "npm run dev", "p3")));
        assert!(!pins_immediately(&runs(4, "Codex · shell", "git status", "")));
        assert!(Row::of(over(runs(5, "run_operation", "echo ok", "p5"), Outcome::Succeeded, 325)).is_quiet());
    }
}
