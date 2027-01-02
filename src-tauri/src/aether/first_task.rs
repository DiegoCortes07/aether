//! What happens to a new agent's first instruction once its text is in the terminal: Enter, and whether the agent
//! took it.
//!
//! A terminal's text says little about readiness, and the same screen means different things in different programs, so
//! readiness does not depend on a particular prompt glyph. The typed text is watched for in the agent's input and
//! Enter follows only once it shows there: an Enter into a screen that does not show the text answers whatever took that
//! screen (a live run confirmed Codex's «Update now» that way). What the Enter did is then observed: the agent's own
//! events in the feed, or a terminal that keeps working. Enter is pressed again only when the program itself said it
//! refused the last one (Pi and Gentle Shell keep the text in their editor and print `STARTUP_REFUSAL` while they are
//! still starting).
use crate::assistant::actions::echo::{beyond_task, carries, echoed, needle, screen_shows, split_prompt_echo, squeeze};
use crate::assistant::actions::{targets, Terminals};
use crate::assistant::Assistant;
use crate::model::Kind;
use crate::terminal::protocol::{native_launch_owner, ExpectedOwner, SessionInfo, PROGRAM_AGY};
use std::time::{Duration, Instant};

/// How much of the terminal's end is read: all the host gives. It is a transcript in the order the bytes arrived, not a
/// screen, so a status line painted early sits above everything painted after it (Gentle Shell's «waiting for input»
/// was measured 153 lines from the end once its startup notices were out).
pub(super) const SCREEN_LINES: usize = crate::terminal::protocol::MAX_TAIL_LINES;

/// Pi's (and so Gentle Shell's) answer to an Enter that arrives before its startup ends. The text stays in its editor.
const STARTUP_REFUSAL: &str = "Startup is still in progress";

/// Gentle Shell's own word for an input that takes text.
const GENTLE_SHELL_READY: &str = "waiting for input";

/// A terminal that wrote something this recently is busy.
const BUSY_IDLE_MS: u64 = 700;

/// At most this many Enters for one instruction, all but the first after a refusal the program stated.
const MAX_PRESSES: usize = 8;

/// The host gives us a transcript, not a rendered screen. A fresh, recognizable composer below a dialog makes
/// the older dialog historical. A highlighted option (e.g. `❯ 1. Yes`) is not a composer, and any question that
/// appears *below* the composer still blocks input.
///
/// Claude Code's composer is also known by the marker it folds a long paste into («❯ [Pasted text #1 +41 lines]»): a
/// task typed there is all the line holds, and no option of a dialog reads like that. Without it a folded task left no
/// composer to find, and the whole screen was judged again (2026-12-19).
pub(super) fn current_input<'a>(program: &str, screen: &'a [String]) -> &'a [String] {
    composer_slice(program, screen).unwrap_or(screen)
}

/// The tail of `screen` starting at the agent's own composer line, or `None` when no recognizable composer is drawn
/// (for instance while the agent is streaming tool output mid-turn).
pub(super) fn composer_slice<'a>(program: &str, screen: &'a [String]) -> Option<&'a [String]> {
    use crate::terminal::protocol::{PROGRAM_AGY, PROGRAM_CLAUDE, PROGRAM_CODEX};
    let at = screen.iter().enumerate().rev().find_map(|(i, line)| {
        let line = line.trim().trim_matches('│').trim();
        let footer = || screen[i + 1..].iter().take(4).any(|l| {
            let t = l.trim();
            t.starts_with("? for shortcuts")
                || t.contains("for shortcuts")
                || t.contains("ctrl+c to exit")
                || t.contains("shift+tab to cycle")
                || t.contains("bypass permissions on")
        });
        // The transcript drops cursor moves, so the marker can arrive with its spaces gone.
        let folded = || line.strip_prefix(['❯', '>']).is_some_and(|rest| squeeze(rest).to_lowercase().starts_with("[pastedtext#"));
        let menu_option = |rest: &str| rest.trim_start().chars().next().is_some_and(|c| c.is_ascii_digit());
        match program {
            PROGRAM_CLAUDE if line == "❯" || folded()
                || (line.starts_with("❯ ") && !menu_option(&line["❯".len()..]) && footer()) => Some(i),
            PROGRAM_CODEX if line == "›" || (line.starts_with("› ") && !menu_option(&line["›".len()..]) && footer()) => Some(i),
            PROGRAM_AGY if line == ">" || folded()
                || (line.starts_with("> ") && !menu_option(&line[1..]) && footer()) => Some(i),
            _ => None,
        }
    });
    at.map(|i| &screen[i..])
}

pub(super) fn asks_now(program: &str, screen: &[String]) -> bool {
    super::looks_like_question(current_input(program, screen)) || super::live_wait::detect(program, screen).is_some()
}

/// Codex can paint an input and shortcuts *before* deciding whether to ask about
/// folder trust. The loading label may already have disappeared from the drawn
/// screen, while the transcript still records it just below the startup banner.
pub(super) fn codex_starting(program: &str, transcript: &[String], drawn: Option<&[String]>) -> bool {
    if program != crate::terminal::protocol::PROGRAM_CODEX { return false; }
    let loading = |rows: &[String]| {
        let header = rows.iter().rposition(|line| squeeze(line).contains("OpenAICodex"));
        header.is_some_and(|i| rows[i..].iter().take(4).any(|line| {
            squeeze(line).trim_matches('│').eq_ignore_ascii_case("loading")
        }))
    };
    let screen = drawn.unwrap_or(transcript);
    if !loading(transcript) && !loading(screen) { return false; }
    // The loaded pane replaces the placeholder with its permissions line or
    // agent navigation footer. These are startup signals, not grant decisions.
    !screen.iter().any(|line| {
        let text = squeeze(line).to_ascii_lowercase();
        text.trim_start_matches('│').starts_with("permissions:")
            || (text.contains("foragents") && text.contains("forshortcuts"))
    })
}

/// The waits of one delivery, all in proportion to the time a new agent gets to be ready (60 s outside the tests).
#[derive(Debug, Clone, Copy)]
pub(super) struct Pace {
    /// How long a new agent stands at a question of its own before the user is told. The host answers the folder question
    /// by itself well within it.
    pub tell: Duration,
    /// How long a program that states its readiness is waited for before its silence is taken as readiness.
    pub declared: Duration,
    /// How long the typed text is watched for in the terminal. Without it there is no Enter: a program still
    /// starting shows it late (Gentle Shell took 30 s once), a dialog never does.
    echo: Duration,
    /// Between the text showing and Enter: an Enter right behind a burst of text can be read as part of a paste.
    settle: Duration,
    /// How long, from the first Enter, the agent has to show it took the instruction.
    confirm: Duration,
    /// How long the terminal must keep writing to count as working, and twice this of silence after an Enter that
    /// nothing refused ends the wait: an agent that took a task shows it at once.
    sustain: Duration,
    /// How long a refused terminal must be quiet before Enter is tried again.
    quiet: Duration,
    poll: Duration,
}

impl Pace {
    pub(super) fn of(wait: Duration) -> Self {
        let confirm = wait.mul_f32(0.75);
        Self {
            tell: wait / 12,
            declared: wait / 3,
            echo: confirm,
            settle: (confirm / 30).min(Duration::from_millis(300)),
            confirm,
            sustain: confirm / 30,
            quiet: confirm / 30,
            poll: (confirm / 150).clamp(Duration::from_millis(5), Duration::from_millis(50)),
        }
    }
}

/// What the user reads while a new agent stands at a question of its own: which agent, and what `rows` show that it asks.
pub(super) fn waits_for_user(mission: Option<&str>, host: &SessionInfo, rows: &[String]) -> String {
    let clean = crate::assistant::clean;
    let program = clean(&host.program, 30);
    let agent = match mission {
        Some(slug) => format!("El agente de la misión «{slug}» ({program})"),
        None => format!("El agente nuevo de «{}» ({program})", clean(crate::assistant::base_name(&host.cwd), 60)),
    };
    let asked = super::screen_prompt::question(rows).map_or_else(String::new, |asked| format!(": «{}»", crate::assistant::redact(&asked)));
    format!("{agent} espera tu respuesta en su terminal{asked}. Cuando le contestes, le paso la tarea.")
}

/// What became of an instruction whose text reached the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Delivery {
    /// The agent took it: `Proof` says how that was seen.
    Started(Proof),
    /// Text and Enter went in and nothing was seen afterwards, either way.
    Sent,
    /// The program kept refusing Enter (still starting); the text waits in its editor.
    Refused,
    /// A question took the screen before Enter, which would have answered it.
    Question,
    /// The Enter itself failed; the text may sit unsent in the input.
    Unsent,
    /// OpenCode exited before the pending Enter; text may have reached its PTY.
    ExitedBeforeSubmit(Option<i64>),
    /// Enter was accepted by the host, but OpenCode exited before receipt was confirmed.
    ExitedAfterEnter(Option<i64>),
    /// Enter was accepted, but there is no current observation of that OpenCode launch.
    EnterUnverified,
    /// The delivery was stopped («parar todo», a cancelled turn) between the text and Enter.
    Stopped,
    /// The text never showed in an input, so Enter was not pressed: something else has the screen.
    Unechoed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Proof {
    /// The agent's own events (a prompt, a tool) reached the feed after the text was typed.
    Feed,
    /// The terminal kept writing after Enter, as an agent at work does.
    Screen,
}

impl Delivery {
    /// Text and Enter both went in.
    pub(super) fn sent(self) -> bool { matches!(self, Delivery::Started(_) | Delivery::Sent | Delivery::ExitedAfterEnter(_) | Delivery::EnterUnverified) }

    /// What the user is told. Typing is never reported as execution: only `Started` says the agent is at work, and
    /// none of them says the work is done.
    pub(super) fn report(self, agent: &str) -> String {
        match self {
            Delivery::Started(Proof::Feed) => format!("Ya le pasé la tarea al agente nuevo ({agent}) y la recibió."),
            Delivery::Started(Proof::Screen) => format!("Ya le pasé la tarea al agente nuevo ({agent}) y se puso a trabajar."),
            Delivery::Sent => format!("Ya le pasé la tarea al agente nuevo ({agent}); aún no veo actividad suya."),
            Delivery::Refused => format!("Escribí la tarea en la terminal del agente nuevo ({agent}), pero sigue arrancando y todavía no la aceptó. El texto quedó en su editor: pulsa Enter en su terminal cuando termine de arrancar."),
            Delivery::Question => format!("Escribí la tarea en la terminal del agente nuevo ({agent}), pero ahora parece estar preguntándote algo y no pulsé Enter para no responderle por ti. Respóndele en su terminal y pulsa Enter para enviarla."),
            Delivery::Stopped => format!("Escribí la tarea en la terminal del agente nuevo ({agent}), pero la entrega se detuvo antes de pulsar Enter. El texto quedó en su entrada sin enviar: pulsa Enter en su terminal si quieres que la haga."),
            Delivery::Unechoed => format!("Escribí la tarea en la terminal del agente nuevo ({agent}), pero no apareció en su entrada y no pulsé Enter: puede haber un aviso o un diálogo en pantalla que Enter habría contestado. Revisa su terminal; no la reenvío para evitar duplicados."),
            Delivery::ExitedAfterEnter(_) | Delivery::EnterUnverified => "Envié Enter, pero no pude confirmar que el agente recibiera la tarea y no la reenviaré.".to_owned(),
            Delivery::Unsent | Delivery::ExitedBeforeSubmit(_) => "No pude confirmar el envío completo de la tarea; puede haberse escrito parcialmente y no la reintentaré para evitar duplicados. La terminal se conserva para inspección.".to_owned(),
        }
    }
}

/// `Some` when `program` says in its own words whether its input takes text, and what it says now; `None` for a
/// program that states nothing, whose quiet screen is all there is to go by.
pub(super) fn declares_ready(program: &str, screen: &[String]) -> Option<bool> {
    (program == crate::terminal::protocol::PROGRAM_GENTLE_SHELL).then(|| shows(screen, GENTLE_SHELL_READY) > 0)
}

/// How many lines of the terminal carry `words`, glued or not.
fn shows(screen: &[String], words: &str) -> usize {
    let mark = squeeze(words);
    screen.iter().filter(|line| squeeze(line).contains(&mark)).count()
}

fn refusals(screen: &[String]) -> usize { shows(screen, STARTUP_REFUSAL) }


/// The screen without the lines that only show the task back. A task's own words («arregla el login», «choose the
/// fastest fix») are the user's, not the agent asking something: judged as a question they would keep Enter away
/// from every task that names one of those words.
fn beyond_echo(screen: &[String], task: &str) -> Vec<String> {
    let whole = squeeze(task).to_lowercase();
    let needle = needle(task).to_lowercase();
    // Only the end of the screen is ever judged as a question, and only the end is worth the comparison.
    screen.iter().skip(screen.len().saturating_sub(40)).filter(|line| {
        let shown = squeeze(line).to_lowercase();
        // A wrapped task shows its later lines without its start, inside whatever frame the input draws.
        let core = shown.trim_matches(|c: char| !c.is_alphanumeric());
        // A short task or a short line could sit inside a real question («login» in «Select login method:»): a task
        // under 12 characters only counts as its own echo when the line is nothing else.
        let starts_it = if needle.chars().count() >= 12 { carries(&shown, &needle) } else { !whole.is_empty() && core == whole };
        let continues_it = core.chars().count() >= 12 && whole.contains(core);
        !starts_it && !continues_it
    }).cloned().collect()
}

/// Enter, from whoever owns the terminal now. The feed links a native launch (Codex, Antigravity, OpenCode) to its
/// session at any moment, and from then on the host refuses the launch's first owner before writing anything: that
/// one proven refusal is tried again as the owner the same launch has now, never as another program's.
fn press(term: &dyn Terminals, hosted: &str, launch: &SessionInfo, owner: &mut ExpectedOwner) -> bool {
    match term.write_guarded(hosted, b"\r", owner) {
        Ok(()) => true,
        Err(e) if e.code == "not_found" && native_launch_owner(launch).as_ref() == Some(&*owner) => {
            let Ok(list) = term.list() else { return false };
            let same_launch = list.iter().any(|s| s.id == hosted && s.alive && s.program == launch.program && s.cwd == launch.cwd && s.started_ms == launch.started_ms);
            let Some(linked) = targets(&list).into_iter().find(|t| t.hosted_id == hosted).and_then(|t| t.owner).filter(|now| same_launch && now != &*owner) else { return false };
            if term.write_guarded(hosted, b"\r", &linked).is_err() { return false; }
            *owner = linked;
            true
        }
        Err(_) => false,
    }
}

fn same_launch(current: &SessionInfo, launch: &SessionInfo) -> bool {
    current.id == launch.id && current.program == launch.program && current.cwd == launch.cwd && current.started_ms == launch.started_ms
}

/// An observed exit of this exact OpenCode launch, including a known exit without a code.
pub(super) fn opencode_exit(term: &dyn Terminals, launch: &SessionInfo) -> Option<Option<i64>> {
    if launch.program != crate::terminal::protocol::PROGRAM_OPENCODE { return None; }
    term.list().ok()?.into_iter().find(|s| !s.alive && same_launch(s, launch)).map(|s| s.exit_code)
}

/// True when the agent that owns the terminal reported doing something since `typed_at`.
fn fed(assistant: &Assistant, owner: &ExpectedOwner, typed_at: u64) -> bool {
    assistant.events().iter().any(|e| e.session_id == owner.session_id && e.ts >= typed_at
        && !matches!(e.kind, Kind::SessionStart | Kind::SessionEnd | Kind::Error))
}

/// The task's text is in the terminal `hosted` (typed at `typed_at`, over the transcript `before` and the drawn screen
/// `drawn_before`, into the launch `launch` as `owner`): presses Enter and reports what came of it. `asks` says whether a screen is a question to the
/// user; `stop` ends the wait; `entered` runs once, when the first Enter is in (a mission's watch starts there).
#[allow(clippy::too_many_arguments)]
pub(super) fn submit(
    term: &dyn Terminals, assistant: &Assistant, hosted: &str, launch: &SessionInfo, owner: ExpectedOwner, task: &str, before: &[String],
    drawn_before: Option<&[String]>, typed_at: u64, pace: Pace, asks: &dyn Fn(&[String]) -> bool, stop: &dyn Fn() -> bool, entered: &mut dyn FnMut(),
) -> Delivery {
    submit_checked(term, assistant, hosted, launch, owner, task, before, drawn_before, typed_at, pace, asks, stop, entered, &|| true)
}

/// A confirmed follow-up may additionally require that the composer still holds exactly that message.
pub(super) fn submit_checked(
    term: &dyn Terminals, assistant: &Assistant, hosted: &str, launch: &SessionInfo, mut owner: ExpectedOwner, task: &str, before: &[String],
    drawn_before: Option<&[String]>, typed_at: u64, pace: Pace, asks: &dyn Fn(&[String]) -> bool, stop: &dyn Fn() -> bool, entered: &mut dyn FnMut(),
    may_press: &dyn Fn() -> bool,
) -> Delivery {
    let read = || term.tail(hosted, SCREEN_LINES).ok();
    let is_opencode = launch.program == crate::terminal::protocol::PROGRAM_OPENCODE;
    let snapshot = || term.list().ok()?.into_iter().find(|s| s.id == hosted && (!is_opencode || same_launch(s, launch)));
    // The screen as the host draws it, when it can: the task wrapped inside the input's frame reads whole there, and a
    // dialog the user already answered is gone from it. The transcript keeps both in pieces (2026-12-01: Claude Code
    // held back as «asking» by its old trust dialog, agy's typed task «not in its input»). An older host draws none,
    // and the transcript is judged as before; so is a delivery whose screen before the typing could not be read, since
    // only what the typing added to the screen can be its echo.
    let drawn = || drawn_before.and_then(|_| term.screen(hosted).ok());
    let old = drawn_before.unwrap_or_default();
    let asking = |transcript: &[String]| match drawn() {
        Some(rows) => asks(&beyond_task(old, &rows, task)),
        None => asks(&beyond_echo(transcript, task)),
    };

    // Enter only follows the text showing in an input. A screen that changed some other way is what a dialog taking
    // the terminal looks like, and Enter there answers it.
    let typed = Instant::now();
    let mut screen = before.to_vec();
    let mut shown = false;
    let mut first_poll = true;
    while !shown && typed.elapsed() < pace.echo {
        if stop() { return Delivery::Stopped; }
        let sleep_for = if first_poll { first_poll = false; pace.poll.min(Duration::from_millis(15)) } else { pace.poll };
        std::thread::sleep(sleep_for);
        if let Some(code) = opencode_exit(term, launch) { return Delivery::ExitedBeforeSubmit(code); }
        let Some(now) = read() else { continue };
        let echoed_tail = echoed(before, &now, task)
            || (launch.program == PROGRAM_AGY && split_prompt_echo(before, &now, task));
        let drawn_now = if echoed_tail { None } else { drawn() };
        shown = echoed_tail || drawn_now.as_ref().is_some_and(|rows| screen_shows(old, rows, task));
        if !shown {
            let is_asking = match drawn_now {
                Some(rows) => asks(&beyond_task(old, &rows, task)),
                None => asks(&beyond_echo(&now, task)),
            };
            if is_asking { return Delivery::Question; }
        }
        screen = now;
    }
    if !shown { return Delivery::Unechoed; }
    std::thread::sleep(pace.settle);

    let mut presses = 0;
    let mut refused = false;
    let mut deadline = Instant::now() + pace.confirm;
    loop {
        if stop() { return if presses == 0 { Delivery::Stopped } else { Delivery::Refused }; }
        if let Some(now) = read() { screen = now; }
        // Enter answers a question: never press it into one, the first time or again. The task's own echo is not one.
        let waiting = crate::assistant::waiting_sessions(&assistant.events()).contains(&owner.session_id);
        if waiting || asking(&screen) { return if presses == 0 { Delivery::Question } else { Delivery::Refused }; }
        let seen = refusals(&screen);
        if let Some(code) = opencode_exit(term, launch) {
            return if presses == 0 { Delivery::ExitedBeforeSubmit(code) } else { Delivery::ExitedAfterEnter(code) };
        }
        if !may_press() { return Delivery::Unsent; }
        if !press(term, hosted, launch, &mut owner) { return if refused { Delivery::Refused } else { Delivery::Unsent }; }
        presses += 1;
        if presses == 1 {
            deadline = Instant::now() + pace.confirm;
            entered();
        }
        let pressed = Instant::now();
        let mut busy_since: Option<Instant> = None;
        let mut rebuffed = false;
        // What that Enter did.
        loop {
            std::thread::sleep(pace.poll);
            // The refusal is read before anything ends the wait: a stop must not report a refused Enter as sent.
            if read().is_some_and(|now| refusals(&now) > seen) { rebuffed = true; refused = true; }
            // A fatal line also resets idle_ms. Use the same exact-launch snapshot for both
            // liveness and activity, and let an observed exit win over screen-based success.
            let current = if is_opencode { snapshot() } else { None };
            if let Some(ended) = current.as_ref().filter(|s| !s.alive) {
                return Delivery::ExitedAfterEnter(ended.exit_code);
            }
            let unverified = is_opencode && current.is_none();
            let finished_wait = || if refused { Delivery::Refused } else if unverified { Delivery::EnterUnverified } else { Delivery::Sent };
            if fed(assistant, &owner, typed_at) { return Delivery::Started(Proof::Feed); }
            if stop() { return finished_wait(); }
            let quiet_for = if is_opencode { current.and_then(|s| s.idle_ms) } else { snapshot().and_then(|s| s.idle_ms) };
            if rebuffed {
                // The program said no: once it stops writing (its startup is over), Enter again.
                if quiet_for.is_some_and(|ms| ms >= pace.quiet.as_millis() as u64) { break; }
            } else {
                match quiet_for {
                    Some(ms) if ms < BUSY_IDLE_MS => {
                        let since = *busy_since.get_or_insert_with(Instant::now);
                        if since.elapsed() >= pace.sustain { return Delivery::Started(Proof::Screen); }
                    }
                    _ => busy_since = None,
                }
                // A second refusal may print nothing new (the same status line): after one stated refusal, a quiet
                // terminal with no sign of work is still holding the text.
                if refused && busy_since.is_none() && pressed.elapsed() >= pace.quiet * 2 { break; }
                // Nothing refused it and the terminal went quiet again: more waiting would only delay the report.
                if !refused && pressed.elapsed() >= pace.sustain * 4 && quiet_for.is_some_and(|ms| ms >= (pace.sustain * 2).as_millis() as u64) { return Delivery::Sent; }
            }
            if Instant::now() >= deadline { return finished_wait(); }
        }
        if presses >= MAX_PRESSES || Instant::now() >= deadline { return Delivery::Refused; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &[&str]) -> Vec<String> { text.iter().map(|l| l.to_string()).collect() }

    #[test]
    fn the_echo_is_found_through_glued_words_and_only_counts_the_task() {
        let task = "Responde solo con la palabra: hola";
        let before = lines(&["›   type, or / for commands", "~\\Aether"]);
        let with = |line: &str| { let mut now = before.clone(); now.push(line.into()); now };
        assert!(echoed(&before, &with("› Responde solo con la palabra: hola"), task));
        // The transcript drops cursor moves, so a repaint can arrive with its spaces gone.
        assert!(echoed(&before, &with("›Respondesoloconlapalabra:hola"), task));
        // ...and a program that repaints only changed cells loses a few characters of it.
        assert!(echoed(&before, &with("› Respnde solo con l palabra: hola"), task));
        assert!(!echoed(&before, &before, task), "nothing new on screen");
        assert!(!echoed(&before, &with("› 1. Update now (runs `npm install -g @openai/codex`)"), task));
        assert!(!echoed(&before, &with("  btw, chained-pr, cognitive-doc-design, gentle-ai, gentle-ai-branch-pr, responde, solo, con, la, palabra"), "revisa el README y dime qué falta"));
        assert!(!echoed(&before, &with("anything"), "   "), "an empty needle matches nothing");
        // A line that was already there is not the echo, even when it reads like the task.
        assert!(!echoed(&with("› Responde solo con la palabra: hola"), &with("› Responde solo con la palabra: hola"), task));
    }

    #[test]
    fn the_tasks_own_words_are_not_the_agent_asking_something() {
        let asks = |screen: &[String]| screen.iter().any(|line| ["login", "theme", "choose", "allow ", "trust"].iter().any(|k| line.to_lowercase().contains(k)));
        for task in ["arregla el login de la app", "add a dark theme toggle to settings", "choose the fastest fix and apply it", "allow users to export csv"] {
            let echo = lines(&["─ ✿ waiting for input──── [ Panel ] INSERT ─", &format!("› {task}")]);
            assert!(asks(&echo), "the keyword list alone would hold this task back: {task}");
            assert!(!asks(&beyond_echo(&echo, task)), "{task}");
            let asked = lines(&[&format!("› {task}"), "Do you trust the files in this folder?"]);
            assert!(asks(&beyond_echo(&asked, task)), "a real question next to the echo still counts: {task}");
        }
        // A long task wraps: its later lines show no start, inside the frame the input draws.
        let long = "revisa el flujo de login completo y dime si el usuario puede elegir un theme antes de entrar";
        let wrapped = lines(&["│ > revisa el flujo de login completo y dime si el │", "│   usuario puede elegir un theme antes de entrar   │"]);
        assert!(beyond_echo(&wrapped, long).is_empty());
        assert_eq!(beyond_echo(&lines(&["Select login method:", "❯"]), long).len(), 2, "a prompt that is not the task stays");
        // A one-word task hides only its own line, and a short question that repeats a word of the task stays.
        assert_eq!(beyond_echo(&lines(&["› login", "Select login method:"]), "login"), lines(&["Select login method:"]));
        assert_eq!(beyond_echo(&lines(&["Continue?"]), "continue with the plan we agreed").len(), 1);
    }

    /// The rendered screen of Claude Code with a task typed in its input, wrapped by the frame and ending in a short row
    /// that reads like a question word.
    const CLAUDE_TASK: &str = "Corregir dos fallos de Aether al crear varios agentes desde el chat. Confirma que el usuario no tenga que pulsar Intro y nunca contestes un aviso de trust";
    const CLAUDE_TYPED: [&str; 17] = [
        "╭────────────────────────────────────────────╮",
        "│ ✻ Welcome to Claude Code!                  │",
        "│                                            │",
        "│   /help for help, /status for your setup   │",
        "│                                            │",
        "│   cwd: C:\\Users\\dev\\Aether-worktrees\\x   │",
        "╰────────────────────────────────────────────╯",
        "",
        "╭────────────────────────────────────────────╮",
        "│ > Corregir dos fallos de Aether al crear   │",
        "│   varios agentes desde el chat. Confirma   │",
        "│   que el usuario no tenga que pulsar Intro │",
        "│   y nunca contestes un aviso de            │",
        "│   trust                                    │",
        "╰────────────────────────────────────────────╯",
        "  ? for shortcuts",
        "",
    ];

    /// 2026-12-25: OpenCode's input only had room for the last rows of two long tasks: they were typed and never sent.
    #[test]
    fn an_input_that_only_shows_the_end_of_a_long_task_shows_the_task() {
        let task = "Objetivo: Arreglar el envío | Contexto: el carrito está en src/carrito.js y las pruebas en test/carrito.test.js | Restricciones: ocúpate solo del envío; el cupón lo trabaja otro agente en esta misma carpeta, no toques esa parte.";
        let empty = lines(&["┃ Ask anything…", "┃", "Build · DeepSeek"]);
        let scrolled = lines(&["┃ ocúpate solo del envío; el cupón lo trabaja otro", "┃ agente en esta misma carpeta, no toques esa parte.", "Build · DeepSeek"]);
        assert!(screen_shows(&empty, &scrolled, task));
        assert!(!screen_shows(&scrolled, &scrolled, task), "what was there before the typing proves nothing");
        for part in [&["┃ no toques esa parte."][..], &["┃ ocúpate solo del envío; el cupón lo trabaja otro"][..], &["¿Confías en esta carpeta?", "1. Sí"][..]] {
            assert!(!screen_shows(&empty, &lines(part), task), "{part:?}");
        }
    }

    #[test]
    fn a_rendered_screen_shows_a_wrapped_task_and_its_last_short_row_is_not_a_question() {
        let typed = lines(&CLAUDE_TYPED);
        let empty_input: Vec<String> = typed.iter().map(|row| if row.contains("Corregir") || row.contains("varios") || row.contains("que el") || row.contains("y nunca") || row.contains("trust") { "│                                            │".into() } else { row.clone() }).collect();
        assert!(screen_shows(&empty_input, &typed, CLAUDE_TASK));
        let rest = beyond_task(&empty_input, &typed, CLAUDE_TASK);
        assert!(!rest.iter().any(|row| row.contains("trust") || row.contains("Corregir")), "{rest:?}");
        assert!(!asks_now("claude", &rest));
        // The same task before it is typed: nothing shows it, and the welcome is no question either.
        assert!(!screen_shows(&[], &empty_input, CLAUDE_TASK));
        assert!(!asks_now("claude", &empty_input));
        // Claude Code's trust dialog on screen: the task is nowhere and the screen asks.
        let dialog = lines(&["Do you trust the files in this folder?", "", "❯ 1. Yes, proceed", "  2. No, exit", "", "Enter to confirm · Esc to exit"]);
        assert!(!screen_shows(&[], &dialog, CLAUDE_TASK));
        assert!(asks_now("claude", &beyond_task(&[], &dialog, CLAUDE_TASK)));
        // A dialog drawn under the typed task still counts, even when the task names the same words.
        let mut both = typed.clone();
        both.extend(lines(&["Do you want to allow this edit?", "❯ 1. Yes", "  2. No"]));
        assert!(asks_now("claude", &beyond_task(&empty_input, &both, CLAUDE_TASK)));
    }

    /// Independent verifier, 2026-12-01: what the host draws is a whole 30-row screen, and a dialog sits at its top.
    #[test]
    fn a_dialog_at_the_top_of_a_mostly_blank_screen_is_still_a_question() {
        let pad = |rows: &[&str]| { let mut all = lines(rows); all.resize(30, String::new()); all };
        let trust = pad(&["Do you trust the files in this folder?", "", "C:\\Users\\dev\\x", "", "Claude Code may read files in this folder.", "",
            "❯ 1. Yes, proceed", "  2. No, exit", "", "Enter to confirm · Esc to exit"]);
        let codex = pad(&["✨ Update available! 0.169.1 -> 0.170.0", "", "› 1. Update now (runs `npm install -g @openai/codex`)", "  2. Skip", "  3. Skip until next version", "", "Press enter to continue"]);
        for (program, screen) in [("claude", &trust), ("codex", &codex)] {
            assert!(asks_now(program, crate::assistant::actions::echo::drawn_end(screen)), "{program}");
            assert!(asks_now(program, &beyond_task(&[], screen, "arregla el login")), "{program}");
        }
    }

    /// Independent verifier, 2026-12-01: a task that starts with the words of a dialog already on screen. The dialog's
    /// rows were there before the typing, so they are never its echo, and the screen still asks.
    #[test]
    fn a_dialog_that_was_on_screen_before_the_typing_is_never_the_tasks_echo() {
        let before = lines(&["Do you trust the files in this folder?", "", "❯ 1. Yes, proceed", "  2. No, exit", "", "Enter to confirm · Esc to exit"]);
        let task = "Do you trust the files in this folder? explica ese aviso al usuario";
        assert!(!screen_shows(&before, &before, task));
        assert!(asks_now("claude", &beyond_task(&before, &before, task)));
        let permission = lines(&["Do you want to proceed with this command now?", "❯ 1. Yes", "  2. No, and tell Claude what to do differently (esc)"]);
        let task = "Do you want to proceed with this command now? dime qué hace";
        assert!(!screen_shows(&permission, &permission, task));
        assert!(asks_now("claude", &beyond_task(&permission, &permission, task)));
        // A paste marker that was already there is not this task's either.
        assert!(!screen_shows(&lines(&["> [Pasted text #1 +3 lines]"]), &lines(&["> [Pasted text #1 +3 lines]"]), task));
    }

    /// Claude Code 2.1 with a long task in its input: the task is folded into a marker, and the footer gains a hint.
    const CLAUDE_RULE: &str = "────────────────────────────────────────────────────────────────────";
    fn claude_composer(input: &str, footer: &str) -> Vec<String> {
        lines(&[" ▐▛███▜▌   Claude Code v2.1.353", "▝▜█████▛▘  Fable 5.2 · Claude Max", "  ▘▘ ▝▝    ~\\Aether-worktrees\\demo", "",
            CLAUDE_RULE, input, CLAUDE_RULE, footer])
    }
    const CLAUDE_FOOTER: &str = "  ⏵⏵ bypass permissions on (shift+tab to cycle)";
    const CLAUDE_FOLDED_FOOTER: &str = "  ⏵⏵ bypass permissions on (shift+tab to cycle)                 paste again to expand";

    /// 2026-12-19, twice: the task sat in Claude Code's input as «[Pasted text #1 +N lines]» and Aether said the agent
    /// «parece estar preguntándote algo» instead of pressing Enter.
    #[test]
    fn a_task_claude_folded_into_a_paste_marker_is_not_a_question() {
        let task = "Lee primero el handoff y corrige los tres defectos. ".repeat(40);
        let before = claude_composer("❯ ", CLAUDE_FOOTER);
        let folded = claude_composer("❯ [Pasted text #1 +41 lines]", CLAUDE_FOLDED_FOOTER);
        assert!(!asks_now("claude", crate::assistant::actions::echo::drawn_end(&before)), "the empty input was ready");
        assert!(screen_shows(&before, &folded, &task), "the marker is the task's echo");
        // What `submit` judges before Enter: the drawn screen without the task's own rows, and the transcript's end.
        assert!(!asks_now("claude", &beyond_task(&before, &folded, &task)));
        let mut transcript = before.clone();
        transcript.extend(lines(&["❯[Pastedtext#1+41lines]", CLAUDE_RULE, CLAUDE_FOLDED_FOOTER]));
        assert!(!asks_now("claude", &beyond_echo(&transcript, &task)));
        // The hint alone, as the other deliveries read a screen (`looks_like_question` with no composer found).
        assert!(!crate::aether::looks_like_question(&folded));
        assert!(!crate::aether::looks_like_question(&lines(&["Paste again to expand"])));
    }

    #[test]
    fn a_folded_task_makes_what_is_above_it_history_and_a_question_below_it_still_counts() {
        let task = "Lee primero el handoff y corrige los tres defectos. ".repeat(40);
        // The transcript keeps the trust dialog the user already answered above the input that now holds the task.
        let answered = lines(&["Do you trust the files in this folder?", "❯ 1. Yes, proceed", "  2. No, exit", "Enter to confirm · Esc to exit",
            " ▐▛███▜▌   Claude Code v2.1.353", CLAUDE_RULE, "❯ [Pasted text #1 +41 lines]", CLAUDE_RULE, CLAUDE_FOLDED_FOOTER]);
        assert!(crate::aether::looks_like_question(&answered), "judged whole, the old dialog would hold Enter back");
        assert!(!asks_now("claude", &answered));
        assert!(!asks_now("claude", &lines(&["Do you trust the files in this folder?", "│ > [Pasted text #2 +3 lines] │"])), "the framed input of older versions");
        // A dialog drawn under the folded task is live: Enter would answer it.
        let mut asked = answered.clone();
        asked.extend(lines(&["Do you want to allow this edit?", "❯ 1. Yes", "  2. No"]));
        assert!(asks_now("claude", &asked));
        assert!(asks_now("claude", &beyond_task(&[], &asked, &task)));
        // An option of a dialog is never the input, marker or not, and only Claude Code's input is known by its marker.
        let option = lines(&["Do you trust the files in this folder?", "❯ 1. Yes, proceed", "  2. No, exit"]);
        assert!(asks_now("claude", &option));
        assert!(asks_now("codex", &lines(&["Do you trust the files in this folder?", "❯ [Pasted text #1 +41 lines]"])));
    }

    /// What `looks_like_question` asked before stays: a program that asks for something to be pasted is a question.
    #[test]
    fn a_request_to_paste_something_is_still_a_question() {
        for question in ["Paste code here if prompted >", "paste the token and press Enter", "Paste your API key:"] {
            assert!(crate::aether::looks_like_question(&lines(&[question])), "{question}");
            assert!(asks_now("claude", &lines(&["❯ [Pasted text #1 +41 lines]", question, "paste again to expand"])), "{question}");
        }
    }

    #[test]
    fn agys_input_shows_its_task_on_the_rendered_screen_over_its_placeholder() {
        let task = "Quiero arreglar como se visualiza la interfaz del proyecto x y que la vista del chat se sienta mejor";
        let before = lines(&["Antigravity CLI 1.5.20", "", "> Auto mode: edits & safe commands run automatically", "", "  ctrl+c to exit"]);
        assert!(!screen_shows(&[], &before, task));
        let typed = lines(&["Antigravity CLI 1.5.20", "", "> Quiero arreglar como se visualiza la interfaz del proyecto x y que", "  la vista del chat se sienta mejor", "", "  ctrl+c to exit"]);
        assert!(screen_shows(&before, &typed, task));
        assert!(!asks_now("agy", &beyond_task(&before, &typed, task)));
        // A row elsewhere that only shares a few words with the task is not its echo.
        assert!(!screen_shows(&before, &lines(&["la vista del chat"]), task));
        assert!(screen_shows(&before, &lines(&["> [Pasted text #1 +3 lines]"]), task));
    }

    #[test]
    fn a_long_task_folded_by_the_input_counts_as_shown() {
        let task = "revisa ".repeat(200);
        for marker in ["> [Pasted text #1 +3 lines]", "› [Pasted Content 1200 chars]", "[paste #1 +12 lines]"] {
            assert!(echoed(&lines(&["ready"]), &lines(&["ready", marker]), &task), "{marker}");
        }
        assert!(!echoed(&lines(&["ready"]), &lines(&["ready", "pasted nothing", "Update available"]), &task));
    }

    #[test]
    fn codex_starting_uses_the_transcript_signal_but_the_current_loaded_screen() {
        let loading = lines(&[">_ OpenAI Codex (v0.178.0)", "     loading", "› Ask Codex to do anything", "? for shortcuts"]);
        let placeholder = lines(&[">_ OpenAI Codex (v0.178.0)", "› Ask Codex to do anything", "? for shortcuts"]);
        assert!(codex_starting("codex", &loading, Some(&placeholder)));
        assert!(codex_starting("codex", &loading, None));
        for signal in ["permissions: Default", "← for agents · ? for shortcuts"] {
            let current = lines(&["› Ask Codex to do anything", signal]);
            assert!(!codex_starting("codex", &loading, Some(&current)));
        }
        assert!(!codex_starting("codex", &lines(&["loading"]), None));
        assert!(!codex_starting("claude", &loading, None));
    }

    #[test]
    fn a_refusal_or_a_ready_label_is_found_with_its_spaces_gone() {
        assert_eq!(refusals(&lines(&[" Startup is still in progress", "Startupisstillinprogress", "startup notes"])), 2);
        assert_eq!(declares_ready("gentle-shell", &lines(&["─✿waitingforinput──"])), Some(true));
    }

    #[test]
    fn only_gentle_shell_states_its_readiness_and_only_with_its_own_label() {
        // Captured from Gentle Shell 4.8.0 in the terminal host: the status rule comes long before the last lines.
        let ready = lines(&["─ ✿ waiting for input──────── [ Panel ] INSERT ─", "›   type, or / for commands", " Package Updates Available"]);
        let starting = lines(&["Warning: No project session found with id 'x'; creating a new session with that id."]);
        assert_eq!(declares_ready("gentle-shell", &ready), Some(true));
        assert_eq!(declares_ready("gentle-shell", &starting), Some(false));
        assert_eq!(declares_ready("claude", &ready), None);
        assert_eq!(declares_ready("codex", &starting), None);
    }

    #[test]
    fn the_pace_follows_the_wait_and_keeps_its_order() {
        let p = Pace::of(Duration::from_secs(60));
        assert_eq!((p.declared, p.confirm, p.echo, p.settle), (Duration::from_secs(20), Duration::from_secs(45), Duration::from_secs(45), Duration::from_millis(300)));
        assert_eq!((p.sustain, p.quiet, p.poll), (Duration::from_millis(1_500), Duration::from_millis(1_500), Duration::from_millis(50)));
        let quick = Pace::of(Duration::from_millis(1_500));
        assert!(quick.poll < quick.quiet && quick.quiet <= quick.sustain && quick.sustain < quick.echo && quick.echo <= quick.confirm);
    }

    #[test]
    fn only_a_started_delivery_says_the_agent_is_at_work_and_none_says_it_finished() {
        for outcome in [Delivery::Started(Proof::Feed), Delivery::Started(Proof::Screen), Delivery::Sent, Delivery::Refused, Delivery::Question, Delivery::Stopped, Delivery::Unechoed, Delivery::Unsent] {
            let text = outcome.report("gentle-shell");
            assert_eq!(text.starts_with("Ya le pasé la tarea"), outcome.sent(), "{text}");
            assert!(!text.contains("terminó") && !text.contains("completó la tarea"), "{text}");
        }
        assert!(Delivery::Sent.report("codex").contains("aún no veo actividad suya"));
        assert!(Delivery::Refused.report("gentle-shell").contains("quedó en su editor"));
    }

    #[test]
    fn composer_slice_recognizes_placeholder_composers_and_returns_none_while_streaming() {
        let agy_idle = lines(&["Fixed login token verification.", "", "> Auto mode: edits & safe commands", "  ctrl+c to exit"]);
        assert_eq!(composer_slice("agy", &agy_idle).unwrap()[0], "> Auto mode: edits & safe commands");
        let claude_idle = lines(&["Fixed login flow.", "❯ Try \"run tests\"", "  ? for shortcuts"]);
        assert_eq!(composer_slice("claude", &claude_idle).unwrap()[0], "❯ Try \"run tests\"");
        let streaming = lines(&["● Editing src/auth/login.rs", "+ fn allow_login() {}", "+ fn deny_login() {}"]);
        assert!(composer_slice("claude", &streaming).is_none());
        assert!(composer_slice("agy", &streaming).is_none());
        let menu = lines(&["Do you trust this folder?", "❯ 1. Yes, proceed", "  2. No, exit", "  ? for shortcuts"]);
        assert!(composer_slice("claude", &menu).is_none(), "a numbered menu option is never a composer");
    }
}
