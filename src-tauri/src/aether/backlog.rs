//! What a model reply left behind a question to the user.
//!
//! One question is open at a time, so a turn ends on the first call that asks. The action calls that came after it in
//! the same reply, and the actions the turn had left refused, wait here until that question is answered in time. A «no» or a
//! yes that went through lets the queue go on: each call is dispatched through the turn's own gates
//! (`Aether::dispatch_call`), so it is refused, asked and audited exactly as it would have been inside its turn. Being
//! queued authorizes nothing.
//!
//! The backlog belongs to the question it was kept behind (`Aether::question_identity`): the answer to any other
//! question never runs it. An answer after the question ran out, a message that is neither yes nor no, a new model turn, «parar todo», `forget` and a new or
//! compacted conversation drop it.
use super::*;
use std::collections::VecDeque;

/// Action calls queued from one reply. The ones past it are not dispatched from here: the model is told about them
/// when it goes on with the request, so it can call them again.
pub(super) const MAX_QUEUED: usize = 8;

/// Characters the ledger note of what was left gives to all its calls together.
const LEFT_CHARS: usize = 700;

pub(super) struct Backlog {
    /// The question it waits behind.
    question: String,
    /// The user's words of the turn that asked: what a queued call is mediated against, and what a continuation goes on with.
    pub(super) request: String,
    /// The profile that turn was bound to.
    pub(super) profile: Option<String>,
    calls: VecDeque<Call>,
    /// The action calls of the reply past `MAX_QUEUED`.
    overflow: Vec<Call>,
    /// Action tools the turn left refused, with the reason (the loop's `unrun`), never a security block.
    pub(super) refused: Vec<(String, String)>,
    /// How many tasks of the reply were already put to the user or run, the call that asked included.
    attended: usize,
    /// The call that asked and the ones queued behind it.
    total: usize,
}

impl Backlog {
    /// What the turn of `request` leaves when its call `asking` asks: `later` are the calls of the same reply after that
    /// one, `unrun` the actions the turn had left refused. `None` when it leaves nothing.
    pub(super) fn after_ask(request: &str, profile: Option<&str>, asking: &Call, later: &[Call], unrun: &[(String, String)]) -> Option<Self> {
        let mut actions = later.iter().filter(|call| !READ_ONLY_TOOLS.contains(&call.tool.as_str())).cloned();
        let calls: VecDeque<Call> = actions.by_ref().take(MAX_QUEUED).collect();
        let overflow: Vec<Call> = actions.collect();
        let refused = unrun.iter().filter(|(_, why)| !why.starts_with("Bloqueado por seguridad")).cloned().collect();
        let total = calls.len() + 1;
        let mut backlog = Self { question: String::new(), request: request.to_owned(), profile: profile.map(str::to_owned), calls, overflow, refused, attended: 1, total };
        backlog.asked(&asking.tool);
        (backlog.has_calls() || backlog.unfinished()).then_some(backlog)
    }

    pub(super) fn has_calls(&self) -> bool { !self.calls.is_empty() }

    /// Whether something is left that only the model can go back to: a refused action, or a call that was not queued.
    pub(super) fn unfinished(&self) -> bool { !self.refused.is_empty() || !self.overflow.is_empty() }

    /// The next queued call, with its place among the tasks of its reply («N de M»).
    pub(super) fn next(&mut self) -> Option<(Call, usize, usize)> {
        let call = self.calls.pop_front()?;
        self.attended += 1;
        Some((call, self.attended, self.total))
    }

    /// A call of `tool` got as far as its question: whatever the turn refused that tool for is behind it. Left in the
    /// list, the continuation would tell the model to call again something the user is already deciding.
    pub(super) fn asked(&mut self, tool: &str) {
        let tool = clean(tool, 40);
        self.refused.retain(|(t, _)| *t != tool);
    }

    /// Keeps the refused list as the turn loop keeps `unrun`: a tool that ran is no longer refused, one refused now is.
    pub(super) fn record(&mut self, tool: &str, result: &str) {
        self.asked(tool);
        if let Some(why) = result.strip_prefix("refused: ") {
            if !why.starts_with("Bloqueado por seguridad") { self.refused.push((clean(tool, 40), clean(why, 160))); }
        }
    }

    /// What the model is told, when it goes on with the request, about what is still not done: the refused actions and
    /// the calls that were not queued.
    pub(super) fn unfinished_seed(&self) -> Vec<String> {
        let mut seeds: Vec<String> = self.refused.iter().take(3).map(|(tool, why)| format!(
            "[AETHER] refused earlier in this same request and still not done: {tool} ({}). The request is not finished: if what was just confirmed removes that reason, call {tool} again now, in this reply.\n",
            why.trim().trim_end_matches('.'),
        )).collect();
        seeds.extend(self.overflow.iter().map(|call| not_run_seed("asked in the same reply and never run (only its first calls are queued)", call)));
        seeds
    }

    /// Everything that waits, as results for a model step that takes the request over (the step after a confirmed
    /// edit): the model calls again what is still needed, and its turn keeps a backlog of its own if it asks.
    pub(super) fn handover(&self) -> Vec<String> {
        let mut seeds: Vec<String> = self.calls.iter().map(|call| not_run_seed("queued from the reply that proposed the edit, not run yet", call)).collect();
        seeds.extend(self.unfinished_seed());
        seeds
    }

    /// The ledger note of what a closed question left undone, so the model can offer it again. `None`: nothing was left.
    pub(super) fn left_note(&self) -> Option<String> {
        if !self.has_calls() && !self.unfinished() { return None; }
        let each = (LEFT_CHARS / (self.calls.len() + self.overflow.len()).max(1)).max(80);
        let mut items: Vec<String> = self.calls.iter().chain(&self.overflow).map(|call| call_text(call, each)).collect();
        items.extend(self.refused.iter().take(3).map(|(tool, why)| format!("{tool} (se rechazó: {})", clean(why, 120))));
        Some(format!("quedaron sin hacer estos encargos de la petición «{}», en cola tras una pregunta que se cerró: {}", clean(&self.request, 200), items.join("; ")))
    }
}

/// A queued call in a line: its tool and its arguments.
fn call_text(call: &Call, max: usize) -> String { clean(&format!("{} {}", clean(&call.tool, 40), call.args), max) }

/// One call the model never got a result for, as a line of the results it reads next.
fn not_run_seed(what: &str, call: &Call) -> String {
    format!("[AETHER] {what}: {}. Call it again now, in this reply, if it is still needed.\n", call_text(call, 400))
}

/// What the user is told about a queued call that ran without asking, in one line.
fn queued_line(tool: &str, result: &str) -> String {
    let tool = clean(tool, 40);
    if let Some(why) = result.strip_prefix("refused: ") {
        return format!("No se ejecutó: {tool} — {}.", clean(why, 160).trim().trim_end_matches('.'));
    }
    match result.strip_prefix("done: ") {
        Some(done) => format!("Hecho ({tool}): {}", clean(done, 200)),
        None => format!("{tool}: {}", clean(result, 200)),
    }
}

/// What goes on after an answered question, for the turn that answered it.
pub(super) struct Resume<'a> {
    /// What the answer itself got as a reply, and whether the screen already has it.
    pub head: String,
    pub head_spoken: bool,
    /// The answer was a yes and what it confirmed ran.
    pub ran: bool,
    /// What was confirmed (`Pending::summary`).
    pub confirmed: String,
    pub user_limit: usize,
    pub history: &'a [(String, String)],
    pub session_id: Option<&'a str>,
    pub engine: &'a crate::assistant::engine::EngineSnapshot,
    pub save_transcript: bool,
}

/// Steps of the model continuation after a yes: a call, a correction of it, and the answer.
const CONTINUE_STEPS: usize = 3;

impl Aether {
    /// What stays the same while a question is the same one: a launch keeps its id from the picker to its approval
    /// card, an action its single-use token, an operation what it would do. A picker that ran out has no identity left.
    pub(super) fn question_identity(&self) -> Option<String> {
        if let Some(view) = self.launch_selection() { return Some(format!("launch:{}", view.id)); }
        let slot = self.pending.lock().unwrap();
        Some(match slot.as_ref()? {
            Pending::LaunchApproval(approval, _) => format!("launch:{}", approval.id),
            Pending::Selection(s) => format!("picker:{}", s.expires_at),
            Pending::Action { token, .. } => format!("action:{token}"),
            Pending::Op { op, .. } => format!("{}:{}", op.kind(), clean(&op_summary(op), 300)),
        })
    }

    /// Keeps `backlog` behind the question open now. With no question open nothing would ever take it up, so what it
    /// held is noted for the model instead.
    pub(super) fn keep_backlog(&self, backlog: Option<Backlog>) {
        let Some(mut backlog) = backlog.filter(|b| b.has_calls() || b.unfinished()) else { return };
        match self.question_identity() {
            Some(question) => {
                backlog.question = question;
                *self.backlog.lock().unwrap() = Some(backlog);
            }
            None => self.note_left(&backlog),
        }
    }

    /// The backlog that waits behind `question`, taken out. One kept behind another question is dropped, with a note of
    /// what it held: that question closed without an answer.
    pub(super) fn take_backlog(&self, question: Option<&str>) -> Option<Backlog> {
        let backlog = self.backlog.lock().unwrap().take()?;
        if question == Some(backlog.question.as_str()) { return Some(backlog); }
        self.note_left(&backlog);
        None
    }

    /// Drops what waits, in silence: «parar todo», `forget`, a new conversation, a new model turn.
    pub(super) fn drop_backlog(&self) { *self.backlog.lock().unwrap() = None; }

    /// Drops what waits and notes it for the model's next prompt: the question closed on something that was not an answer.
    pub(super) fn close_backlog(&self) {
        let taken = self.backlog.lock().unwrap().take();
        if let Some(backlog) = taken { self.note_left(&backlog); }
    }

    fn note_left(&self, backlog: &Backlog) {
        if let Some(note) = backlog.left_note() { self.ledger.note(&note); }
    }

    /// Goes on with what waited behind the question just answered, and returns the whole reply of the turn. The reply to
    /// the answer comes first; then a line for each queued call that ran; then the question of the first one that asks
    /// («Siguiente encargo (N de M)»), with the rest kept behind it. Once nothing is queued, a yes whose action ran
    /// gives the model one continuation of the original request, with what that turn left undone in front of it.
    /// Nothing runs after a stop, and with nothing to go on with the reply is the answer's own, said once.
    pub(super) fn resume_backlog(&self, mut backlog: Backlog, resume: Resume) -> String {
        let Resume { head, head_spoken, ran, confirmed, user_limit, history, session_id, engine, save_transcript } = resume;
        let say_head = || if !head_spoken { self.speak_turn(&head, true, save_transcript); };
        // A question the answered task opened itself (the delegation after a failed check) is the one open now.
        if self.pending.lock().unwrap().is_some() {
            self.keep_backlog(Some(backlog));
            say_head();
            return head;
        }
        let stopped = || self.stop.load(Ordering::SeqCst);
        // The answer's own reply reaches the screen before the next card does.
        say_head();
        if stopped() || !(backlog.has_calls() || (ran && backlog.unfinished())) { return head; }
        let mut said: Vec<String> = Vec::new();
        let mut results: Vec<String> = Vec::new();
        let mut asked = false;
        while !stopped() {
            let Some((call, place, total)) = backlog.next() else { break };
            match self.dispatch_call(&call, &backlog.request, backlog.profile.as_deref(), None, context::TOOL_RESULT_BYTES.saturating_sub(128), None) {
                ToolOutcome::Result(text) => {
                    backlog.record(&call.tool, &text);
                    said.push(queued_line(&call.tool, &text));
                    results.push(format!("tool: {} -> {}\n", clean(&call.tool, 30), clean(&text, 400)));
                }
                ToolOutcome::Ask(question) => {
                    said.push(format!("Siguiente encargo ({place} de {total}): {question}"));
                    backlog.asked(&call.tool);
                    asked = true;
                    break;
                }
            }
        }
        let answered = clean(&head, 300);
        let mut reply = head;
        if !said.is_empty() {
            let more = said.join("\n\n");
            self.speak_turn(&more, true, save_transcript);
            reply = format!("{reply}\n\n{more}");
        }
        if asked {
            if !stopped() { self.keep_backlog(Some(backlog)); }
            return reply;
        }
        if stopped() || !ran || !backlog.unfinished() { return reply; }
        let mut seeds = vec![format!("[AETHER] the user confirmed, and it was done: {} -> {}\n", clean(&confirmed, 300), answered)];
        seeds.extend(results);
        seeds.extend(backlog.unfinished_seed());
        match self.think_with_seed(&backlog.request, user_limit, history, session_id, engine, backlog.profile.as_deref(), seeds, CONTINUE_STEPS, false, None) {
            Ok(continued) if !continued.is_empty() => format!("{reply}\n\n{continued}"),
            _ => reply,
        }
    }
}
