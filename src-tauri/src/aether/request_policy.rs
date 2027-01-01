//! A typed chat request lasts only while the host holds its turn lock.
//! Only the host can bind a completion to an unchanged project request.
use super::{dispatch::global::GlobalKind, refusal::Because, Aether, HostAccess, Op, Pending, ToolOutcome};
use std::cell::Cell;
use std::sync::{atomic::{AtomicBool, Ordering}, Mutex, MutexGuard, PoisonError};

/// The request of the turn, whether the open question is of a command that ran beside it, and who is asking one now.
#[derive(Default)]
pub(super) struct Scope(Mutex<Option<Input>>, AtomicBool, Mutex<()>);

struct Input {
    conversation: Option<String>,
    continuing_job: bool,
    // None means a structured command or explicit selection, not model arguments.
    text: Option<String>,
    // What the user typed since, which the running turn read (`steering.rs`).
    since: Option<String>,
}

pub(super) struct Turn<'a>(&'a Scope);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0 .0.lock().unwrap().take();
    }
}

#[derive(Clone, Copy)]
pub(super) enum Decision<'a> {
    Requested,
    Confirmed(Option<&'a str>),
}

// Audit provenance only. This flag cannot authorize an operation. Background
// jobs write their admission row synchronously, before handing off execution.
thread_local! { static REQUESTED: Cell<bool> = const { Cell::new(false) }; }

pub(super) fn executing_request() -> bool {
    REQUESTED.get()
}

// A command the user typed while a turn runs (`Aether::run_beside`), on a thread of its own. It is their order whatever
// the turn read or whoever opened it, and the turn's rows, its state and its question are not the command's.
thread_local! { static BESIDE: Cell<bool> = const { Cell::new(false) }; }

pub(super) fn beside() -> bool {
    BESIDE.get()
}

pub(super) struct Beside(());

pub(super) fn run_beside() -> Beside {
    BESIDE.set(true);
    Beside(())
}

impl Drop for Beside {
    fn drop(&mut self) {
        BESIDE.set(false);
    }
}

struct AuditScope(bool);
impl Drop for AuditScope {
    fn drop(&mut self) {
        REQUESTED.set(self.0);
    }
}

impl Op {
    pub(super) fn removes_terminal(&self) -> bool {
        matches!(self, Op::DeleteAgent(_) | Op::StopIntegrator(_))
            || matches!(self, Op::GlobalAgents(group) if matches!(group.kind, GlobalKind::Stop))
            || matches!(self, Op::CloudMachine(ask) if ask.stops_agent())
    }
}

impl Pending {
    pub(super) fn removes_terminal(&self, assistant: &super::Assistant) -> bool {
        match self {
            Self::Action { token, .. } => assistant.removes_terminal(token),
            Self::Op { op, .. } => op.removes_terminal(),
            Self::Batch(batch) => batch.pending().any(|p| p.removes_terminal(assistant)),
            Self::LaunchApproval(_, inner) => inner.removes_terminal(assistant),
            Self::Selection(_) => false,
        }
    }
}

impl Aether {
    pub(super) fn direct_chat(&self) -> bool {
        self.host_access == HostAccess::Interactive
    }

    pub(super) fn enter_request(&self, text: Option<&str>) -> Turn<'_> {
        if text.is_some() { self.nothing_handed_over(); }
        self.bind_request(text, false)
    }

    /// The host marked every arrival as a project job with the same origin.
    /// Never derive authority from output, a truncated summary or an old order
    /// overtaken by a newer message. Stop/undo invalidate the origin in waits.
    pub(super) fn continue_project_request(&self, request: &str) -> Option<Turn<'_>> {
        if !self.direct_chat() || !self.waits.waking() {
            return None;
        }
        let original = super::questionnaire::chosen(request);
        if original.is_empty()
            || original.contains('…')
            || self.waits.origin(self.conversation_key().as_ref()).request() != original
        {
            return None;
        }
        Some(self.bind_request(Some(&original), true))
    }

    fn bind_request(&self, text: Option<&str>, continuing_job: bool) -> Turn<'_> {
        let conversation = self.conversation_key();
        *self.request_scope.0.lock().unwrap() =
            Some(Input { conversation, continuing_job, text: text.map(str::to_owned), since: None });
        Turn(&self.request_scope)
    }

    /// Words the user typed while the turn runs: as much their request as the line that started it.
    pub(super) fn extend_request(&self, said: &str) {
        if let Some(input) = self.request_scope.0.lock().unwrap().as_mut() {
            if let Some(text) = &mut input.text { *text = super::questionnaire::and_said(text, said); }
            input.since = Some(input.since.take().map_or_else(|| said.to_owned(), |before| format!("{before}\n\n{said}")));
        }
    }

    pub(super) fn typed_since(&self) -> Option<String> {
        self.request_scope.0.lock().unwrap().as_ref()?.since.clone()
    }

    /// What the turn does without asking closes an older question of its own. The card of a command typed beside it stays,
    /// and such a command closes nobody's.
    pub(super) fn drop_own_question(&self) {
        if !beside() && !self.question_is_beside() {
            self.drop_pending();
        }
    }

    /// Held from announcing a card until its question is kept: nobody else asks meanwhile, so an answer always finds the
    /// question that is on screen.
    pub(super) fn asking_alone(&self) -> MutexGuard<'_, ()> {
        self.request_scope.2.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The right to ask now. Only one question is open: the turn's takes the place of any other, and a command typed beside
    /// it does not ask while one waits.
    pub(super) fn ask_now(&self) -> Result<MutexGuard<'_, ()>, ToolOutcome> {
        let asking = self.asking_alone();
        if beside() && self.question_expires().is_some() {
            return Err(ToolOutcome::Result(format!("refused: {}", Because::State.says("hay otra pregunta abierta; respóndela y vuelve a pedirlo"))));
        }
        self.drop_pending();
        Ok(asking)
    }

    pub(super) fn open_question(&self, pending: Pending) {
        let mut slot = self.pending.lock().unwrap();
        self.question_is_mine();
        *slot = Some(pending);
    }

    /// The question about to enter the slot, whose lock is held, belongs to who asks it: the turn or a command beside it.
    pub(super) fn question_is_mine(&self) {
        self.request_scope.1.store(beside(), Ordering::SeqCst);
    }

    /// The question in the slot, whose lock is held, was answered or closed.
    pub(super) fn question_gone(&self) {
        self.request_scope.1.store(false, Ordering::SeqCst);
    }

    pub(super) fn question_is_beside(&self) -> bool {
        self.request_scope.1.load(Ordering::SeqCst)
    }

    /// Whether the open question is of a command that ran beside the turn: its answer does not wait for the turn.
    pub(crate) fn asks_beside(&self) -> bool {
        self.question_is_beside() && self.question_expires().is_some()
    }

    /// Whether the turn stopped at a question of its own. The card of a command typed beside it holds nothing of the turn back.
    pub(super) fn turn_asks(&self) -> bool {
        let slot = self.pending.lock().unwrap();
        slot.as_ref().is_some_and(|open| open.expires_at() >= crate::collector::now_ms()) && !self.question_is_beside()
    }

    pub(super) fn requested_action(&self) -> bool {
        if beside() {
            return self.direct_chat() && !self.read_only_host();
        }
        if !self.direct_chat() || self.read_only_host() || self.stop.load(Ordering::SeqCst) || self.web_tainted() {
            return false;
        }
        let chat = self.conversation_key();
        self.request_scope.0.lock().unwrap().as_ref().is_some_and(|input| {
            input.conversation == chat && (!self.waits.unasked() || (input.continuing_job && self.waits.waking()))
        })
    }

    /// What the user typed for the turn that runs. Empty when nobody asked for it, and for a command.
    pub(super) fn order_text(&self) -> String {
        if !self.requested_action() {
            return String::new();
        }
        let scope = self.request_scope.0.lock().unwrap();
        scope.as_ref().and_then(|input| input.text.as_deref()).map(super::questionnaire::chosen).unwrap_or_default()
    }

    /// Provider callbacks have no user text of their own. Check the same host
    /// order as the tool path, not the provider's command or description.
    pub(super) fn check_native_build(&self, command: &str) -> Result<(), String> {
        if super::processes::is_build_command(command) {
            let order = self.request_scope.0.lock().unwrap().as_ref().and_then(|i| i.text.clone()).unwrap_or_default();
            if let Some(reason) = self.build_refusal(&order, super::operation::TOOL) {
                return Err(reason.to_owned());
            }
        }
        Ok(())
    }

    /// A build location is not a choice of source branches. An inferred
    /// delivery must not silently take an unrelated worktree along with it.
    pub(super) fn requested_delivery<'a>(&self, target: &str, sources: impl Iterator<Item = &'a str>) -> bool {
        if !self.direct_chat() {
            return true;
        }
        if !self.requested_action() {
            return false;
        }
        let scope = self.request_scope.0.lock().unwrap();
        let Some(input) = scope.as_ref() else { return false };
        let Some(text) = &input.text else { return true };
        delivery_matches(&super::questionnaire::chosen(text), target, sources)
    }

    /// The plan is already validated. Use the same executor (including the
    /// final admission, expiry, audit and target checks), never a synthetic yes.
    pub(super) fn run_requested(&self, pending: Pending) -> ToolOutcome {
        if !self.requested_action() || pending.removes_terminal(&self.assistant) {
            self.discard_prepared(&pending);
            return self.refuse("request", "Esta acción necesita una petición directa en el chat activo.");
        }
        let edit = matches!(pending, Pending::Op { op: Op::Edit(_), .. });
        let mut ran = false;
        let mut receipt = None;
        let _audit = AuditScope(REQUESTED.replace(true));
        let result =
            self.execute_prepared(pending, Decision::Requested, crate::collector::now_ms(), &mut ran, &mut receipt);
        let text = match receipt {
            Some(observation) => format!("{result}\n{observation}"),
            None => result,
        };
        // An edit was already allowed when it gets here: what stops it then is a failure.
        ToolOutcome::Result(if ran { text } else { format!("{}: {text}", if edit { "failed" } else { "refused" }) })
    }
}

fn delivery_matches<'a>(text: &str, target: &str, mut sources: impl Iterator<Item = &'a str>) -> bool {
    let names = text
        .split(|c: char| c.is_whitespace() || "«»\"'`,;:()[]".contains(c))
        .map(|word| word.trim_end_matches(['.', '?', '!']))
        .collect::<Vec<_>>();
    names.contains(&target)
        && sources.all(|source| {
            if names.contains(&source) {
                return true;
            }
            // Aether labels its worktrees with the mission slug and short id, not
            // necessarily the fully qualified Git ref. Match whole labels only.
            let Some(topic) = source.strip_prefix("aether/") else { return false };
            let Some((slug, id)) = topic.rsplit_once('-') else { return false };
            id.len() == 6
                && id.bytes().all(|c| c.is_ascii_hexdigit())
                && names.iter().any(|name| {
                    !name.is_empty() && (*name == topic || *name == slug || name.strip_prefix('#') == Some(id))
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choosing_a_build_machine_does_not_select_an_unrelated_branch() {
        let topic = "aether/another-task-bb7ecb";
        for request in
            ["Compila en la nube (VM)", "Integra aether/other en main", "Integra aether/another-task-bb7ecb en develop"]
        {
            assert!(!delivery_matches(request, "main", [topic].into_iter()));
        }
        assert!(delivery_matches("Integra «aether/another-task-bb7ecb» en main.", "main", [topic].into_iter()));
        assert!(delivery_matches(
            "Integra #bb7ecb y sin-confirmacion-extra-vm en main",
            "main",
            [topic, "aether/sin-confirmacion-extra-vm-965ada"].into_iter()
        ));
        assert!(!delivery_matches("Integra #965ada en main", "main", [topic].into_iter()));
    }
}
