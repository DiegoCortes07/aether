//! What a turn may do is bound to the user's typed words, and only while the host holds its turn lock.
//! Those words may outlive their turn as an order (`waits.rs`): only the host binds them again, to the
//! news of what they started or to the answer that completes them.
use super::questionnaire::{asked_for, chosen};
use super::{dispatch::global::GlobalKind, refusal::Because, Aether, HostAccess, Op, Pending, ToolOutcome};
use std::cell::Cell;
use std::sync::{atomic::Ordering, Mutex};

#[derive(Default)]
pub(super) struct Scope(Mutex<Option<Input>>);

struct Input {
    conversation: Option<String>,
    // The text is an order that was kept, whole, and not only the message of this turn.
    continuing_job: bool,
    // None means a structured command or explicit selection, not model arguments.
    text: Option<String>,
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
        self.bind_request(text, false)
    }

    /// The host marked every arrival as a job of the same order. The words come from that order, whole, and
    /// never from output or from the summary the turn reads. A stop, `/undo` or words against it close it in waits.
    pub(super) fn continue_project_request(&self) -> Option<Turn<'_>> {
        if !self.direct_chat() || !self.waits.waking() {
            return None;
        }
        let order = self.waits.order(self.conversation_key().as_ref())?;
        Some(self.bind_request(Some(&order), true))
    }

    /// What the user typed or chose goes on with `order`, which already has it as its last answer.
    pub(super) fn join_request(&self, order: String) -> Option<Turn<'_>> {
        self.direct_chat().then(|| self.bind_request(Some(&order), true))
    }

    /// A choice on a launch screen that opens no turn: it answers the order that opened the screen, when one did.
    pub(super) fn enter_choice(&self) -> Turn<'_> {
        let order = self.waits.heard(self.conversation_key().as_ref(), None, None);
        self.bind_request(order.as_deref(), order.is_some())
    }

    fn bind_request(&self, text: Option<&str>, continuing_job: bool) -> Turn<'_> {
        let conversation = self.conversation_key();
        *self.request_scope.0.lock().unwrap() =
            Some(Input { conversation, continuing_job, text: text.map(str::to_owned) });
        Turn(&self.request_scope)
    }

    pub(super) fn requested_action(&self) -> bool {
        if !self.direct_chat() || self.read_only_host() || self.stop.load(Ordering::SeqCst) || self.web_tainted() {
            return false;
        }
        let chat = self.conversation_key();
        self.request_scope.0.lock().unwrap().as_ref().is_some_and(|input| {
            input.conversation == chat && (!self.waits.unasked() || (input.continuing_job && self.waits.goes_on()))
        })
    }

    /// The user's words this turn acts for. None when it acts for none, or for something they chose on a screen.
    pub(super) fn requested_words(&self) -> Option<String> {
        if !self.requested_action() {
            return None;
        }
        self.request_scope.0.lock().unwrap().as_ref().and_then(|input| input.text.clone())
    }

    /// The same when they are an order that was kept: more than the message of this turn, or than what its news quote.
    pub(super) fn kept_order(&self) -> Option<String> {
        let kept = self.request_scope.0.lock().unwrap().as_ref().is_some_and(|input| input.continuing_job);
        kept.then(|| self.requested_words()).flatten()
    }

    /// Provider callbacks have no user text of their own. Check the same host
    /// order as the tool path, not the provider's command or description.
    pub(super) fn check_native_build(&self, command: &str) -> Result<(), String> {
        if super::processes::is_build_command(command) {
            let order = self.request_scope.0.lock().unwrap().as_ref().and_then(|i| i.text.clone()).unwrap_or_default();
            if let Some(reason) = self.build_refusal(&order, super::operation::TOOL) {
                return Err(reason);
            }
        }
        Ok(())
    }

    /// A build location is not a choice of source branches. An inferred
    /// delivery must not silently take an unrelated worktree along with it:
    /// only the ones its words name, and the ones of the agents it launched.
    pub(super) fn requested_delivery<'a>(&self, target: &str, sources: impl Iterator<Item = &'a str>) -> bool {
        if !self.direct_chat() {
            return true;
        }
        if !self.requested_action() {
            return false;
        }
        let launched = self.waits.launched_here(self.conversation_key().as_ref());
        let scope = self.request_scope.0.lock().unwrap();
        let Some(input) = scope.as_ref() else { return false };
        let Some(text) = &input.text else { return true };
        let sources = sources.filter(|source| !launched.iter().any(|branch| branch == source));
        delivery_matches(text, target, sources)
    }

    /// The plan is already validated. Use the same executor (including the
    /// final admission, expiry, audit and target checks), never a synthetic yes.
    pub(super) fn run_requested(&self, pending: Pending) -> ToolOutcome {
        if !self.requested_action() || pending.removes_terminal(&self.assistant) {
            self.discard_prepared(&pending);
            return self.refuse("request", &Because::Permission.says(
                "Nadie ha pedido esto en el chat, o lo que lo pedía ya se cerró. Cuéntale qué harías y pregúntaselo en una frase: con su «sí» se hace.",
            ));
        }
        let mut ran = false;
        let mut receipt = None;
        let _audit = AuditScope(REQUESTED.replace(true));
        let result =
            self.execute_prepared(pending, Decision::Requested, crate::collector::now_ms(), &mut ran, &mut receipt);
        let text = match receipt {
            Some(observation) => format!("{result}\n{observation}"),
            None => result,
        };
        ToolOutcome::Result(if ran { text } else { format!("refused: {text}") })
    }
}

/// The words of `text`, without the marks that a name may have around it.
fn names(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || "«»\"'`,;:()[]".contains(c))
        .map(|word| word.trim_end_matches(['.', '?', '!']))
        .filter(|word| !word.is_empty())
}

fn delivery_matches<'a>(text: &str, target: &str, mut sources: impl Iterator<Item = &'a str>) -> bool {
    let said = chosen(text);
    let names = names(&said).collect::<Vec<_>>();
    names.contains(&target)
        && sent_to(text, target)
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
                && names.iter().any(|name| *name == topic || *name == slug || name.strip_prefix('#') == Some(id))
        })
}

/// Whether the answers in the order `text` leave `target` as the place it goes to: the last one they named, and none they
/// rejected since. The order itself may name several, each for its own.
pub(super) fn sent_to(text: &str, target: &str) -> bool {
    let (said, own) = (chosen(text), asked_for(text).lines().count());
    let (mut only, mut rejected) = (None, false);
    for (branch, wanted) in corrected(&said, own) {
        if branch == target { rejected = !wanted; }
        only = if wanted { Some(branch) } else { only.filter(|only| *only != branch) };
    }
    only.map_or(!rejected, |branch| branch == target)
}

/// Where each of their answers, the lines after `own`, sends it: «no, mejor en develop». False for the place it rejects:
/// «no en main» or «en main no» about an order that had named it.
fn corrected(text: &str, own: usize) -> impl Iterator<Item = (&str, bool)> {
    // «En la nube», «en español» and «en 5 minutos» name none.
    const BRANCHES: [&str; 14] = [
        "main", "master", "trunk", "develop", "development", "dev", "staging", "stage", "release", "hotfix", "production", "prod", "preview", "next",
    ];
    let is_branch = |name: &str| BRANCHES.contains(&name.to_lowercase().as_str())
        || name.starts_with(char::is_alphabetic) && name.contains(['/', '-', '_']);
    text.lines().enumerate().skip(own).filter_map(move |(at, answer)| {
        let answer = super::questionnaire::bare(answer);
        let named = |branch: &str| text.lines().take(at).any(|line| names(line).any(|name| name == branch));
        if let [.., branch, no] = names(answer.split([',', ';']).next()?).collect::<Vec<_>>()[..] {
            if no.eq_ignore_ascii_case("no") { return named(branch).then_some((branch, false)); }
        }
        let mut words = names(answer).peekable();
        let no = words.next_if(|word| word.eq_ignore_ascii_case("no")).is_some();
        let to = words.next().is_some_and(|word| ["en", "a", "in", "into", "to"].contains(&word.to_lowercase().as_str()));
        let branch = words.next().filter(|branch| to && (is_branch(branch) || no && named(branch)))?;
        Some((branch, !no || !named(branch)))
    })
}

#[cfg(test)]
mod tests {
    use super::super::questionnaire::{BETWEEN, DECIDED};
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

    /// Their last word on where it goes counts, and not the first.
    #[test]
    fn an_answer_that_changes_the_target_leaves_the_first_one_out() {
        let order = |answers: &str| answers.lines().fold("Integra alfa en main y compila".to_owned(), |order, answer| format!("{order}{DECIDED}- Respuesta{BETWEEN}{answer}"));
        for answer in ["no, en develop", "no en develop", "no mejor en develop", "mejor en develop", "sí, pero en develop", "en develop"] {
            assert!(!delivery_matches(&order(answer), "main", ["alfa"].into_iter()), "{answer}");
            assert!(delivery_matches(&order(answer), "develop", ["alfa"].into_iter()), "{answer}");
        }
        for answer in ["sí", "en la nube", "En este PC", "en paralelo", "sí, y compila en la nube", "no lo borres en develop", "en español", "mejor en inglés", "en 5 minutos", "a las 10"] {
            assert!(delivery_matches(&order(answer), "main", ["alfa"].into_iter()), "{answer}");
        }
        for answer in ["no en main", "en main no", "sí, pero en main no", "main no", "en main no, en develop"] {
            assert!(!delivery_matches(&order(answer), "main", ["alfa"].into_iter()), "{answer}: they said where it does not go");
        }
        assert!(delivery_matches(&order("en main no, en develop"), "develop", ["alfa"].into_iter()));
        for answer in ["en develop no", "beta no", "todavía no"] { assert!(delivery_matches(&order(answer), "main", ["alfa"].into_iter()), "{answer}"); }
        // What they reject later does not bring the first one back.
        for (answers, goes) in [("mejor en develop\nalfa no", "develop"), ("en main no\nen develop", "develop"), ("en develop\nno en develop\nen main", "main")] {
            for target in ["main", "develop"] { assert_eq!(delivery_matches(&order(answers), target, std::iter::empty()), target == goes, "{answers}: {target}"); }
        }
        // Nor is a line of the order itself an answer.
        assert!(delivery_matches("En main arregla el login\nen develop actualiza la guía\nintegra alfa en main", "main", ["alfa"].into_iter()));
    }
}
