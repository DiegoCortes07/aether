//! Each command is checked and audited independently. In the interactive chat it is a job, and its call answers with its
//! evidence or with its name; a supervised proposal waits for its card.
use super::processes::{self, job::{self, Start, Told, Work}, Kind, Running};
use super::refusal::{self, Because};
use super::{activity::Trace, batch, operation::{self, Diagnostic, Plan, TOOL}, workspace::Runner, Aether, AetherEvent, Call, Op, ToolOutcome, MAX_PHRASE};
use crate::{assistant::clean, verify::exec};
use std::sync::{atomic::Ordering, Arc};
use std::time::Duration;

impl Aether {
    pub(super) fn stop_process_tool(&self, call: &Call, selected: bool, order: Option<&str>) -> ToolOutcome {
        if self.read_only_host() || self.stop.load(Ordering::SeqCst) {
            return self.refuse(processes::STOP_TOOL, "No puedo detener un proceso en un servicio de solo lectura ni después de cancelar.");
        }
        if batch::collecting() {
            return self.refuse(processes::STOP_TOOL, "Detener un proceso requiere una propuesta individual, fuera de un lote.");
        }
        match processes::Stop::prepare(self, call, order) {
            Ok(plan) if plan.is_program() && self.direct_chat() && !selected => self.close_program(plan),
            Ok(plan) if selected => self.ask_op_card(Op::StopProcess(Box::new(plan)), Vec::new()),
            Ok(plan) => self.ask_op(Op::StopProcess(Box::new(plan)), Vec::new()),
            Err(why) => self.refuse(processes::STOP_TOOL, &why),
        }
    }

    pub(super) fn operation_tool(&self, call: &Call, selected: bool) -> ToolOutcome {
        if self.read_only_host() || self.stop.load(Ordering::SeqCst) {
            return self.refuse(TOOL, &Because::State.says("No puedo ejecutar comandos en un servicio de solo lectura ni después de cancelar."));
        }
        if batch::collecting() {
            return self.refuse(TOOL, &Because::Arguments.says("Propón un comando por separado, fuera de un lote, y espera su resultado."));
        }
        if self.direct_chat() && !selected { return self.command_job(call); }
        if !self.turn_edits_frozen() {
            return self.ask_edits_on(TOOL);
        }
        let plan = match Plan::prepare(self, call) { Ok(plan) => plan, Err(why) => return self.refuse(TOOL, &why) };
        let op = Op::Operation(Box::new(plan.clone()));
        let Some(diagnostic) = plan.diagnostic(false) else {
            let danger = vec!["comando con los permisos de tu usuario, sin aislamiento".into()];
            return if selected { self.ask_op_card(op, danger) } else { self.ask_op(op, danger) };
        };
        let result = self.run_audited(&op, false, |_| operation::outcome_text(&plan.look(diagnostic, &*self.runner, plan.activity(self))));
        self.emit(AetherEvent::Tool { tool: TOOL.into(), ok: result.is_ok(), summary: status(&result) });
        ToolOutcome::Result(observation(&plan, &result))
    }

    /// In the interactive chat the order of the turn is the permission, and the command is a job: its call answers with its
    /// end, or with its name when it takes longer.
    fn command_job(&self, call: &Call) -> ToolOutcome {
        let plan = match Plan::read(self, call) { Ok(plan) => plan, Err(why) => return self.refuse(TOOL, &why) };
        let (op, title) = (Op::Operation(Box::new(plan.clone())), plan.activity_label());
        let start = Start { kind: Kind::Operation, title: title.clone(), folder: plan.place(), approved: false, patience: plan.background().then_some(Duration::ZERO) };
        let diagnostic = plan.diagnostic(true);
        let before = (diagnostic.is_none() && !plan.project().as_os_str().is_empty()).then(|| self.own_command_before(plan.project())).flatten();
        let changes = self.own_command_changes.clone();
        let told = self.run_job(&op, start, || Ok(Command { diagnostic, trace: Some(plan.activity(self)), runner: self.runner.clone(), plan, before, changes }));
        let (ok, summary, duration, answer) = match told {
            Err(why) => return self.refuse(TOOL, &refusal::of_kind(Because::State, &why)),
            Ok(Told::Running { id, last }) => (true, format!("{id} sigue en marcha"), None, job::goes_on(&id, &title, &last)),
            Ok(Told::Ended { end: Err(why), .. }) => (false, why.clone(), None, format!("failed: {why}")),
            Ok(Told::Ended { id, end: Ok(run) }) => {
                if let Some(why) = operation::not_started(&run) { return self.refuse(TOOL, &why); }
                let (ok, head) = (operation::went_well(&run), operation::receipt(&run));
                let answer = job::ended(&id, &format!("{}{head}", if ok { "" } else { "failed: " }), &run.output, run.truncated);
                (ok, head, Some(u128::from(run.duration_ms)), answer)
            }
        };
        self.emit_console(AetherEvent::Tool { tool: TOOL.into(), ok, summary }, None, duration);
        ToolOutcome::Result(answer)
    }

    /// A refusal before admission is not a command failure. Never feed one into an automatic retry.
    pub(super) fn confirm_operation(
        &self, op: &Op, plan: &Plan, confirmation: Option<&str>, ran: &mut bool,
        receipt: &mut Option<String>,
    ) -> String {
        if confirmation != Some(MAX_PHRASE) {
            return "No ejecuté el comando: falta la autorización escrita de esta operación.".into();
        }
        if self.goes_on_alone() {
            return match self.start_operation(op, plan) {
                Ok(started) => { *ran = true; started }
                Err(why) => format!("No pude iniciar la operación: {}", refusal::bare(&why)),
            };
        }
        let mut duration = None;
        let result = self.run_audited(op, true, |_| {
            let run = plan.execute(&self.stop, plan.activity(self), "PC");
            duration = Some(u128::from(run.duration_ms));
            let result = operation::outcome_text(&run);
            if !self.stop.load(Ordering::SeqCst) {
                *receipt = Some(observation(plan, &result));
            }
            result
        });
        *ran = result.is_ok();
        let header = status(&result);
        self.emit_console(AetherEvent::Tool { tool: TOOL.into(), ok: *ran, summary: header.clone() }, None, duration);
        header
    }

    /// Its card is closed by now: nobody waits for it, and its end brings the model back.
    fn start_operation(&self, op: &Op, plan: &Plan) -> Result<String, String> {
        let start = Start { kind: Kind::Operation, title: plan.target(), folder: plan.place(), approved: true, patience: Some(Duration::ZERO) };
        let told = self.run_job(op, start, || Ok(Command { diagnostic: None, trace: Some(plan.activity(self)), runner: self.runner.clone(), plan: plan.clone(), before: None, changes: self.own_command_changes.clone() }))?;
        let (Told::Running { id, .. } | Told::Ended { id, .. }) = told;
        Ok(format!("Operación registrada. {} Cuando termine, seguiré con tu petición.", processes::controls(&id)))
    }
}

/// A command as the work of a job. A `diagnostic` needs no shell.
struct Command { plan: Plan, diagnostic: Option<Diagnostic>, trace: Option<Trace>, runner: Arc<dyn Runner>, before: Option<super::OwnCommandBefore>, changes: Arc<std::sync::Mutex<Vec<super::OwnCommandChange>>> }

impl Work for Command {
    type End = exec::Run;

    fn run(&mut self, task: &Running) -> Result<exec::Run, String> {
        let mut trace = self.trace.take().ok_or("este comando ya se ejecutó")?;
        trace.at("PC", task.id());
        let run = match self.diagnostic.take() {
            Some(diagnostic) => self.plan.look(diagnostic, &*self.runner, trace),
            None => self.plan.execute(&task.stop, trace, &format!("PC · {}", task.id())),
        };
        if let Some(before) = self.before.take() {
            Aether::own_command_after(before, &*self.runner, &self.changes);
        }
        Ok(run)
    }

    fn state(&self, end: &Result<exec::Run, String>) -> (bool, String) {
        match end { Ok(run) => (operation::went_well(run), operation::how(run)), Err(why) => (false, clean(why, 200)) }
    }

    fn tell(self, id: &str, _: Option<&Aether>, end: Result<exec::Run, String>) -> String {
        let cut = end.as_ref().is_ok_and(|run| run.truncated);
        let (well, output) = match end.and_then(|run| operation::outcome_text(&run)) { Ok(text) => (true, text), Err(text) => (false, text) };
        job::news(TOOL, id, well, &self.plan.summary(), &output, cut)
    }
}

/// The first line is generated locally by the runner. Only the model needs the diagnostic tail.
fn status(result: &Result<String, String>) -> String {
    let text = match result { Ok(text) | Err(text) => text };
    refusal::bare(text.lines().next().unwrap_or("Sin resultado de la operación.")).to_owned()
}

fn observation(plan: &Plan, result: &Result<String, String>) -> String {
    let (Ok(output) | Err(output)) = result;
    job::observed(TOOL, result.is_ok(), &plan.summary(), output)
}
