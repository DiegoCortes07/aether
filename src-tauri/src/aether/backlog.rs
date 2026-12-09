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
const MAX_STEPS_QUEUED: usize = 8;
const TASK_CHARS: usize = 160;

/// Only explicit sequence markers divide a request; numbers elsewhere (such as «crea 2 agentes») do not.
pub(super) fn split_chained_request(request: &str) -> Vec<String> {
    fn clause(text: &str) -> &str {
        text.trim_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '.'))
    }
    // Sequence words inside quoted instructions or code are content of the enclosing step.
    let mut quote = None;
    let words: Vec<_> = request.split_whitespace().map(|word| {
        let outside = quote.is_none();
        for c in word.chars() {
            if quote == Some(c) { quote = None; }
            else if quote.is_none() {
                quote = match c { '«' => Some('»'), '“' => Some('”'), '"' | '`' => Some(c), _ => None };
            }
        }
        (word.as_ptr() as usize - request.as_ptr() as usize, word, outside)
    }).collect();
    let mut numbered = Vec::new();
    let mut expected = 1;
    for &(start, word, outside) in &words {
        if !outside { continue; }
        let marker = word.strip_suffix(')').or_else(|| word.strip_suffix('.'));
        if marker.and_then(|n| n.parse::<usize>().ok()) == Some(expected) && (expected != 1 || start == 0 || request[..start].trim().is_empty()) {
            numbered.push((start, start + word.len()));
            expected += 1;
        }
    }
    if numbered.len() > 1 {
        let parts: Vec<_> = numbered.iter().enumerate().map(|(i, &(_, from))| {
            clause(&request[from..numbered.get(i + 1).map_or(request.len(), |&(to, _)| to)])
        }).collect();
        if parts.iter().all(|p| !p.is_empty()) { return parts.into_iter().map(str::to_owned).collect(); }
    }

    let token = |i: usize| words.get(i).filter(|&&(_, _, outside)| outside)
        .map_or_else(String::new, |&(_, w, _)| clause(w).to_lowercase());
    let mut parts = Vec::new();
    let mut from = 0;
    let mut i = 0;
    while i < words.len() {
        let first = token(i);
        // A conjunction belongs to the marker only when adjacent: «haz Y, luego…» keeps Y in its clause.
        let spanish_conjunction = first == "y" && words[i].1.eq_ignore_ascii_case("y");
        let conjunction = spanish_conjunction || (first == "and" && words[i].1.eq_ignore_ascii_case("and"));
        let marker = if conjunction { i + 1 } else { i };
        let head = if conjunction { token(marker) } else { first };
        let next = token(marker + 1);
        let width = match (head.as_str(), next.as_str()) {
            ("después" | "luego", "de") => 0,
            ("a", "continuación") | ("por", "último") | ("after", "that") => 2,
            ("luego" | "después" | "finalmente" | "then" | "finally", _) => 1,
            _ => 0,
        };
        if width != 0 && marker + width < words.len() {
            let (end, word, _) = words[marker + width - 1];
            let prefix = request[from..words[i].0].trim_end();
            let after = token(marker + width);
            // An adverb in a feature description is not a new instruction. In particular, «al darle»,
            // «se muestren» and «que estén» introduce dependent clauses, and «poder seleccionar X y luego
            // seleccionar Y» coordinates two infinitives. Leave punctuated infinitive requests alone.
            let descriptive = matches!(head.as_str(), "luego" | "después" | "finalmente" | "a" | "por")
                && (matches!(after.as_str(), "al" | "se" | "que")
                    || (spanish_conjunction && !prefix.ends_with([',', ';', ':', '.', '!', '?'])
                        && ["ar", "er", "ir"].iter().any(|ending| after.ends_with(ending))));
            let before = clause(prefix);
            if descriptive {
                i = marker + width;
                continue;
            }
            if !before.is_empty() {
                parts.push(before.to_owned());
                from = end + word.len();
                i = marker + width;
                continue;
            }
        }
        i += 1;
    }
    let tail = clause(&request[from..]);
    if !tail.is_empty() { parts.push(tail.to_owned()); }
    parts
}

/// Only the user's own explicit launch clauses can justify extra launches after a chain nudge.
pub(super) fn explicit_chain_launches(request: &str) -> usize {
    split_chained_request(request).iter().filter(|step| {
        let lower = step.to_lowercase();
        let mut words = lower.split(|c: char| !c.is_alphabetic() && c != '-').filter(|word| !word.is_empty());
        if !matches!(words.next(), Some("lanza" | "inicia" | "crea" | "abre" | "arranca" | "start" | "launch" | "create" | "spawn" | "dispatch")) {
            return false;
        }
        let object = words.find(|word| !matches!(*word, "un" | "una" | "el" | "la" | "otro" | "otra" | "a" | "an" | "the" | "another"));
        matches!(object, Some("agente" | "misión" | "mision" | "agent" | "mission" | "claude" | "codex" | "agy" | "opencode" | "gentle-shell"))
    }).count()
}

pub(super) fn clean_steps(items: impl IntoIterator<Item = String>) -> Vec<String> {
    items.into_iter().map(|item| step_label(&item)).filter(|label| !label.is_empty()).take(MAX_STEPS_QUEUED).collect()
}

fn step_label(item: &str) -> String { clean(item, TASK_CHARS).trim().to_owned() }

/// Leading inspection verbs identify read-only clauses so helper reads do not consume action steps.
pub(super) fn is_read_clause(clause: &str) -> bool {
    let first = clause.trim_start_matches(|c: char| !c.is_alphabetic())
        .split(|c: char| !c.is_alphabetic())
        .next()
        .unwrap_or("")
        .to_lowercase();
    matches!(first.as_str(),
        "revisa" | "revisar" | "lee" | "leer" | "mira" | "mirar" | "comprueba" | "comprobar" | "verifica" | "verificar"
        | "busca" | "buscar" | "lista" | "listar" | "muestra" | "mostrar" | "inspecciona" | "inspeccionar"
        | "consulta" | "consultar" | "checa" | "chequea" | "ve" | "ver" | "dime" | "explica"
        | "check" | "read" | "inspect" | "list" | "show" | "search" | "find" | "review" | "view" | "see" | "status"
    )
}

fn bounded_labels(items: impl IntoIterator<Item = String>, limit: usize) -> Vec<String> {
    let mut labels = Vec::new();
    for item in items {
        let label = step_label(&item);
        if !label.is_empty() && !labels.contains(&label) { labels.push(label); }
        if labels.len() == limit { break; }
    }
    labels
}

pub(super) fn steps_seed(steps: &[String]) -> String {
    format!("[AETHER] Quedan tareas pendientes de la petición del usuario: {}. Continúa ahora con la siguiente en orden.\n", steps.join("; "))
}

pub(super) struct Backlog {
    /// The question it waits behind.
    question: String,
    /// The user's words of the turn that asked: what a queued call is mediated against, and what a continuation goes on with.
    pub(super) request: String,
    /// Original chat text, kept apart from mediation input and the later confirmation reply.
    pub(super) original: Option<String>,
    /// The profile that turn was bound to.
    pub(super) profile: Option<String>,
    calls: VecDeque<Call>,
    /// The action calls of the reply past `MAX_QUEUED`.
    overflow: Vec<Call>,
    steps: VecDeque<String>,
    /// Action tools the turn left refused, with the reason (the loop's `unrun`), never a security block.
    pub(super) refused: Vec<(String, String)>,
    /// How many tasks of the reply were already put to the user or run, the call that asked included.
    attended: usize,
    /// The call that asked and the ones queued behind it.
    total: usize,
    /// How the queued calls reached the engine: they are dispatched under this transport when the question is answered.
    transport: &'static str,
}

impl Backlog {
    /// What the turn of `request` leaves when its call `asking` asks: `later` are the calls of the same reply after that
    /// one, `unrun` the actions the turn had left refused. `None` when it leaves nothing.
    pub(super) fn after_ask(request: &str, profile: Option<&str>, asking: &Call, later: &[Call], unrun: &[(String, String)], remaining_steps: &[String]) -> Option<Self> {
        // A live test is a single independently approved plan, not a backlog of model actions.
        if asking.tool == super::live_test_tools::PLAN_TOOL { return None; }
        let mut actions = later.iter().filter(|call| !READ_ONLY_TOOLS.contains(&call.tool.as_str())).cloned();
        let calls: VecDeque<Call> = actions.by_ref().take(MAX_QUEUED).collect();
        let overflow: Vec<Call> = actions.collect();
        let refused = unrun.iter().filter(|(_, why)| !why.starts_with("Bloqueado por seguridad")).cloned().collect();
        let total = calls.len() + 1;
        let steps = clean_steps(remaining_steps.iter().cloned()).into();
        let mut backlog = Self { question: String::new(), request: request.to_owned(), original: None, profile: profile.map(str::to_owned), calls, overflow, steps, refused, attended: 1, total, transport: "envelope" };
        backlog.asked(&asking.tool);
        (backlog.has_calls() || backlog.unfinished()).then_some(backlog)
    }

    pub(super) fn with_original(mut self, original: Option<&str>) -> Self {
        self.original = original.map(str::to_owned);
        self
    }

    /// The backlog of a native turn: its queued calls came over the MCP bridge, so they read `mcp` when they run.
    pub(super) fn from_native_turn(mut self) -> Self { self.transport = "mcp"; self }

    pub(super) fn has_calls(&self) -> bool { !self.calls.is_empty() }

    /// Whether a continuation is needed for a refused action, an overflow call, or a remaining step.
    pub(super) fn unfinished(&self) -> bool { self.has_steps() || !self.refused.is_empty() || !self.overflow.is_empty() }

    pub(super) fn has_steps(&self) -> bool { !self.steps.is_empty() }

    pub(super) fn pending_labels(&self) -> Vec<String> {
        bounded_labels(self.calls.iter().chain(&self.overflow).map(call_label)
            .chain(self.refused.iter().map(|(tool, why)| format!("{tool} ({why})")))
            .chain(self.steps.iter().cloned()), 3 * MAX_QUEUED)
    }

    /// Edits hand concrete calls back to the model too. Count those ahead of the textual steps so reissuing
    /// one of them does not consume a later clause that has yet to get a call of its own.
    pub(super) fn edit_remaining_steps(&self) -> Vec<String> {
        if !self.has_steps() { return Vec::new(); }
        self.calls.iter().chain(&self.overflow).take(MAX_QUEUED).map(call_label).chain(self.steps.iter().cloned()).collect()
    }

    fn should_continue(&self, ran: bool) -> bool {
        self.has_steps() || !self.overflow.is_empty() || (ran && !self.refused.is_empty())
    }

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
        items.extend(self.steps.iter().cloned());
        Some(format!("quedaron sin hacer estos encargos de la petición «{}», en cola tras una pregunta que se cerró: {}", clean(&self.request, 200), items.join("; ")))
    }
}

fn call_label(call: &Call) -> String {
    let hint = call_hint(call);
    if hint.is_empty() { call.tool.clone() } else { format!("{}: {hint}", call.tool) }
}

/// A queued call in a line: its tool and its arguments.
fn call_text(call: &Call, max: usize) -> String {
    // Unvalidated web proposals can be queued behind another question. Do not echo their arguments.
    if matches!(call.tool.as_str(), super::research::TOOL | super::research::INTENT) { return clean(&call.tool, max); }
    clean(&format!("{} {}", clean(&call.tool, 40), call.args), max)
}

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

/// Model step budget for a continuation after an answer.
pub(super) const CONTINUE_STEPS: usize = 6;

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
        let Some(mut backlog) = backlog.filter(|b| b.has_calls() || b.unfinished()) else {
            self.publish_tasks(Vec::new());
            return;
        };
        match self.question_identity() {
            Some(question) => {
                backlog.question = question;
                let labels = backlog.pending_labels();
                let mut slot = self.backlog.lock().unwrap();
                if self.stop.load(Ordering::SeqCst) { return; }
                *slot = Some(backlog);
                drop(slot);
                self.publish_tasks(labels);
            }
            None => { self.note_left(&backlog); self.publish_tasks(Vec::new()); }
        }
    }

    /// The backlog that waits behind `question`, taken out. One kept behind another question is dropped, with a note of
    /// what it held: that question closed without an answer.
    pub(super) fn take_backlog(&self, question: Option<&str>) -> Option<Backlog> {
        let backlog = self.backlog.lock().unwrap().take()?;
        // A matching take transfers ownership to the running turn, not out of the visible queue.
        if question == Some(backlog.question.as_str()) { return Some(backlog); }
        self.publish_tasks(Vec::new());
        self.note_left(&backlog);
        None
    }

    /// Drops what waits, in silence: «parar todo», `forget`, a new conversation, a new model turn.
    pub(super) fn drop_backlog(&self) {
        *self.backlog.lock().unwrap() = None;
        self.publish_tasks(Vec::new());
    }

    /// Pending work excludes the call currently running or waiting for confirmation.
    /// An expired question clears its waiting backlog so no stale tasks remain visible.
    pub fn pending_tasks(&self) -> Vec<String> {
        if self.backlog.lock().unwrap().is_some() && self.question_expires().is_none() {
            self.close_backlog();
        }
        self.live_tasks.lock().unwrap().clone()
    }

    pub(super) fn publish_tasks(&self, tasks: Vec<String>) {
        let mut current = self.live_tasks.lock().unwrap();
        if *current == tasks || (!tasks.is_empty() && self.stop.load(Ordering::SeqCst)) { return; }
        current.clone_from(&tasks);
        drop(current);
        self.emit(AetherEvent::Tasks { tasks });
    }

    /// Drops what waits and notes it for the model's next prompt: the question closed on something that was not an answer.
    pub(super) fn close_backlog(&self) {
        let taken = self.backlog.lock().unwrap().take();
        self.publish_tasks(Vec::new());
        if let Some(backlog) = taken { self.note_left(&backlog); }
    }

    fn note_left(&self, backlog: &Backlog) {
        if let Some(note) = backlog.left_note() { self.ledger.note(&note); }
    }

    /// Goes on with what waited behind the question just answered, and returns the whole reply of the turn. The reply to
    /// the answer comes first; then a line for each queued call that ran; then the question of the first one that asks
    /// («Siguiente encargo (N de M)»), with the rest kept behind it. Explicit remaining work continues even after a
    /// cancellation or failure; refused-only work still requires an action that ran.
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
        if stopped() || !(backlog.has_calls() || backlog.should_continue(ran)) {
            self.publish_tasks(Vec::new());
            return head;
        }
        let mut said: Vec<String> = Vec::new();
        let mut results: Vec<String> = Vec::new();
        let mut asked = false;
        let mut asked_live_plan = false;
        while !stopped() {
            let Some((call, place, total)) = backlog.next() else { break };
            self.publish_tasks(backlog.pending_labels());
            // The rows and questions of a call read the transport it came over, not the thread of the user's answer.
            let _transport = crate::persistence::transport_scope(backlog.transport);
            match self.dispatch_call_with_origin(&call, &backlog.request, backlog.profile.as_deref(), None, context::TOOL_RESULT_BYTES.saturating_sub(128), None, backlog.original.as_deref()) {
                ToolOutcome::Result(text) => {
                    backlog.record(&call.tool, &text);
                    self.publish_tasks(backlog.pending_labels());
                    said.push(queued_line(&call.tool, &text));
                    results.push(format!("tool: {} -> {}\n", clean(&call.tool, 30), clean(&text, 400)));
                }
                ToolOutcome::Ask(question) => {
                    said.push(format!("Siguiente encargo ({place} de {total}): {question}"));
                    backlog.asked(&call.tool);
                    asked = true;
                    asked_live_plan = call.tool == super::live_test_tools::PLAN_TOOL;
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
            if !stopped() && !asked_live_plan {
                self.keep_backlog(Some(backlog));
            } else if asked_live_plan {
                self.publish_tasks(Vec::new());
            }
            return reply;
        }
        if stopped() || !backlog.should_continue(ran) {
            self.publish_tasks(Vec::new());
            return reply;
        }
        let status = if ran { "the user confirmed, and it was done" } else { "the preceding action failed or was cancelled; do not retry it" };
        let mut seeds = vec![format!("[AETHER] {status}: {} -> {}\n", clean(&confirmed, 300), answered)];
        seeds.extend(results);
        seeds.extend(backlog.unfinished_seed());
        match self.think_with_origin(&backlog.request, user_limit, history, session_id, engine, backlog.profile.as_deref(), seeds, backlog.overflow.iter().take(MAX_QUEUED).map(call_label).chain(backlog.steps.iter().cloned()).collect(), CONTINUE_STEPS, false, None, None, backlog.original.as_deref()) {
            Ok(continued) if !continued.is_empty() => format!("{reply}\n\n{continued}"),
            _ => reply,
        }
    }
}
