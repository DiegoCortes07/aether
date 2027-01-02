//! A check of the interactive chat (`run_command`, or the one that goes with an edit): a job like any other command
//! (`processes::job`), with the limits of its own runner and one at a time (`edit::run::turn`).
use super::processes::{job::{self, Start, Told, Work}, Kind, Running};
use super::{activity::{self, Trace}, background, edit::run::{CommandRun, RunOutcome}, Aether, AetherEvent, Op, RunOp};
use crate::{assistant::clean, persistence::autonomy_tools::check_label};
use std::sync::atomic::AtomicBool;

const TOOL: &str = "run_command";

/// Runs a check, on whatever thread, until it ends or is told to stop.
pub(super) type CheckRun = Box<dyn FnOnce(&AtomicBool) -> Result<CommandRun, String> + Send>;

/// `trace` shows it while it runs. Its call tells the end of one it waits for (`Aether::show_check`).
struct Check {
    op: RunOp,
    run: Option<CheckRun>,
    trace: Option<Trace>,
    ended: Option<(String, activity::Outcome)>,
}

impl Drop for Check {
    fn drop(&mut self) {
        let Some(trace) = self.trace.take() else { return };
        if let Some((id, outcome)) = self.ended.take() {
            trace.finish(outcome, &format!("PC · {id}"));
        }
    }
}

impl Work for Check {
    type End = CommandRun;

    fn run(&mut self, task: &Running) -> Result<CommandRun, String> {
        let run = self.run.take().ok_or("esta comprobación ya se ejecutó")?;
        if let Some(trace) = &mut self.trace {
            trace.at("PC", task.id());
            trace.running(&format!("PC · {}", task.id()));
        }
        let end = run(&task.stop);
        let (outcome, code, why, output) = ending(&end);
        if let Some(trace) = &mut self.trace {
            trace.left(code, why, output);
            if end.is_err() { trace.told(false); }
        }
        self.ended = Some((task.id().to_owned(), outcome));
        end
    }

    fn state(&self, end: &Result<CommandRun, String>) -> (bool, String) {
        let run = match end { Ok(run) => run, Err(why) => return (false, format!("no se ejecutó: {}", clean(why, 200))) };
        let time = background::elapsed(run.duration_ms);
        match &run.outcome {
            RunOutcome::Passed => (true, format!("pasó en {time}")),
            RunOutcome::Failed { .. } => (false, format!("falló en {time}")),
            RunOutcome::TimedOut => (false, format!("se cortó a los {time}, que es su límite")),
            RunOutcome::Stopped => (false, "se detuvo".to_owned()),
            RunOutcome::NotRun(why) => (false, format!("no se ejecutó: {}", clean(why, 200))),
        }
    }

    fn tell(mut self, id: &str, engine: Option<&Aether>, end: Result<CommandRun, String>) -> String {
        if let Some(mut trace) = self.trace.take() {
            let (outcome, code, why, output) = ending(&end);
            trace.left(code, why, output);
            trace.told(false);
            trace.finish(outcome, &format!("PC · {id}"));
        }
        match (engine, end) {
            (Some(engine), Ok(run)) => {
                let (passed, header, footer) = engine.check_verdict(&self.op, &run, false);
                job::news(TOOL, id, passed, &format!("{header}\n{footer}"), &run.output, run.truncated)
            }
            (_, end) => job::news(TOOL, id, false, &self.op.command, &end.err().unwrap_or_default(), false),
        }
    }
}

/// An end as the receipt of the chat has it: how it went, its code, why, and what it wrote.
fn ending(end: &Result<CommandRun, String>) -> (activity::Outcome, Option<i32>, &str, &str) {
    use activity::Outcome as State;
    let run = match end { Ok(run) => run, Err(why) => return (State::Failed, None, why, "") };
    let (state, code, why) = match &run.outcome {
        RunOutcome::Passed => (State::Succeeded, Some(0), ""),
        RunOutcome::Failed { exit_code: Some(code), .. } => (State::Failed, Some(*code), ""),
        RunOutcome::Failed { exit_code: None, detail } => (State::Failed, None, detail.as_str()),
        RunOutcome::TimedOut => (State::Failed, None, "Llegó a su límite de tiempo y se cortó."),
        RunOutcome::Stopped => (State::Cancelled, None, ""),
        RunOutcome::NotRun(why) => (State::Failed, None, why.as_str()),
    };
    (state, code, why, &run.output)
}

/// Bounds a user-facing check verdict strictly under `speak_turn`'s 2,000-char cap (matching `run_command_op`'s
/// `format_bounded(&header, "", &footer)`), never embedding raw console output in saved chat history.
fn format_user_verdict(header: &str, footer: &str) -> String {
    const MAX_SAY_CHARS: usize = 1_880;
    let footer_chars = footer.chars().count();
    if footer_chars >= MAX_SAY_CHARS {
        return footer.chars().take(MAX_SAY_CHARS).collect();
    }
    let max_header_chars = MAX_SAY_CHARS.saturating_sub(footer_chars + 4).min(360);
    let bounded_header: String = if header.chars().count() > max_header_chars {
        let take = max_header_chars.saturating_sub(1);
        format!("{}…", header.chars().take(take).collect::<String>())
    } else {
        header.to_owned()
    };
    format!("{bounded_header}\n\n{footer}")
}

impl Aether {
    /// Whether a check ran, and what it gave its call: an error is that it did not pass. One that goes on comes back by
    /// itself. When `for_user` is true (a confirmed `Op::Run` spoken directly to the user), omits raw console output
    /// (already rendered via `ConsoleMessage::Check`) and internal model tool syntax.
    pub(super) fn check_job(&self, op: &Op, check: &RunOp, for_user: bool) -> (bool, Result<String, String>) {
        let label = check_label(&check.command).ok();
        let title = label.clone().unwrap_or_else(|| "comprobación".into());
        let shown_title = match check.project.file_name().and_then(|s| s.to_str()) {
            Some(name) if !name.is_empty() => format!("{title} · {}", clean(name, 48)),
            _ => title.clone(),
        };
        let start = Start { kind: Kind::Check, title: title.clone(), folder: check.project.to_string_lossy().into_owned(), approved: true, patience: None };
        let told = self.run_job(op, start, || {
            let run = Some(self.check_to_run(check)?);
            let mut trace = self.activity(TOOL, &shown_title);
            trace.told(true);
            Ok(Check { run, op: check.clone(), trace: Some(trace), ended: None })
        });
        let (mut started, mut duration) = (true, None);
        let (summary, result) = match told {
            Ok(Told::Running { id, last }) => {
                let text = if for_user {
                    format!("Inicié comprobación · {title} en segundo plano. {}", super::processes::controls(&id))
                } else {
                    job::goes_on(&id, &title, &last)
                };
                (format!("{id} sigue en marcha"), Ok(text))
            }
            Ok(Told::Ended { id, end: Ok(run) }) => {
                duration = self.show_check(&run);
                started = !matches!(run.outcome, RunOutcome::NotRun(_));
                let (passed, header, footer) = self.check_verdict(check, &run, true);
                let text = if for_user {
                    format_user_verdict(&header, &footer)
                } else {
                    job::ended(&id, &format!("{header}\n{footer}"), &run.output, run.truncated)
                };
                (header, if passed { Ok(text) } else { Err(text) })
            }
            Err(why) | Ok(Told::Ended { end: Err(why), .. }) => { started = false; (why.clone(), Err(why)) }
        };
        let summary = clean(super::refusal::bare(&summary), 160);
        self.emit_console(AetherEvent::Tool { tool: op.kind().into(), ok: result.is_ok(), summary }, label, duration);
        (started, result)
    }
}
