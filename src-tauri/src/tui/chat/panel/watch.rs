//! `/watch` (aether-tui-terminal-manager S13): the terminals the user asked to keep an eye on during this run, and the
//! one chat entry each change of theirs earns: it ended (with its exit code), it started waiting for permission, or it
//! went idle after working. No thread of its own: the panel compares each listing the host observation already makes
//! (`HostObservation::latest_after`), with the state its session's events show (`Engine::session_states`).
use crate::aether::live_wait::{Need, Signal};
use crate::assistant::clean;
use crate::terminal::protocol::SessionInfo;

/// A terminal whose session has no events reads as working below this many ms without output, and as idle from
/// `IDLE_MS` on; in between nothing changes.
const WORKING_MS: u64 = 2_000;
const IDLE_MS: u64 = 10_000;

/// What a watched terminal is doing, as far as Radar can tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Activity {
    Exited(Option<i64>),
    Waiting(Need),
    Working,
    Idle,
}

#[derive(Clone, Debug)]
struct Watched {
    /// The host terminal id (without `t-`).
    id: String,
    program: String,
    title: String,
    /// What the last listing showed; `None` until the first one (the baseline, which says nothing).
    last: Option<Activity>,
}

impl Watched {
    fn label(&self) -> String {
        format!("t-{} ({} · «{}»)", self.id, clean(&self.program, 20), clean(&self.title, 40))
    }
}

/// The watched terminals of this run.
#[derive(Debug, Default)]
pub(super) struct Watch {
    items: Vec<Watched>,
    /// The number of the last listing compared.
    seen: Option<u64>,
}

impl Watch {
    pub(super) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The number of the last listing compared (`HostObservation::latest_after` gives only newer ones).
    pub(super) fn seen(&self) -> Option<u64> {
        self.seen
    }

    /// Starts watching the host terminal `id`, named as the newest listing (`list`) shows it; false when it already was.
    pub(super) fn add(&mut self, id: String, list: Option<&[SessionInfo]>) -> bool {
        if self.items.iter().any(|w| w.id == id) {
            return false;
        }
        let known = list.and_then(|l| l.iter().find(|s| s.id == id));
        let (program, title) = known.map(|s| (s.program.clone(), s.title.clone())).unwrap_or_default();
        self.items.push(Watched { id, program, title, last: None });
        true
    }

    /// What the last listing showed of `id` (for the tests: they wait for a baseline or a change).
    #[cfg(test)]
    pub(super) fn activity_of(&self, id: &str) -> Option<String> {
        self.items.iter().find(|w| w.id == id).and_then(|w| w.last).map(|a| format!("{a:?}"))
    }

    /// Stops watching what `word` names among the watched ones: its `t-` ref or id, or a unique, case-insensitive
    /// prefix of its program or title. The label of the one removed, or every candidate when the word is ambiguous.
    pub(super) fn remove(&mut self, word: &str) -> Result<String, Vec<String>> {
        let id = word.trim().strip_prefix("t-").unwrap_or(word.trim());
        let lower = word.trim().to_lowercase();
        let found: Vec<usize> = match self.items.iter().position(|w| w.id == id) {
            Some(i) => vec![i],
            None => (0..self.items.len())
                .filter(|i| !lower.is_empty() && (self.items[*i].program.to_lowercase().starts_with(&lower) || self.items[*i].title.to_lowercase().starts_with(&lower)))
                .collect(),
        };
        match found.as_slice() {
            [one] => Ok(self.items.remove(*one).label()),
            many => Err(many.iter().map(|i| self.items[*i].label()).collect()),
        }
    }

    /// One line per watched terminal, in the order they were added.
    pub(super) fn labels(&self) -> Vec<String> {
        self.items.iter().map(Watched::label).collect()
    }

    /// Each watched terminal as `/watch off` takes it (its `t-` ref, one word) and as a selector row shows it (its
    /// label), in the order they were added.
    pub(super) fn choices(&self) -> Vec<(String, String)> {
        self.items.iter().map(|w| (format!("t-{}", w.id), w.label())).collect()
    }

    /// The session each watched terminal's agent is (its owner, as the key actions check it), in order; empty when the
    /// listing does not say.
    pub(super) fn sessions(&self, list: &[SessionInfo]) -> Vec<String> {
        self.items
            .iter()
            .map(|w| {
                let terminal = list.iter().find(|s| s.id == w.id);
                terminal
                    .and_then(|s| crate::assistant::actions::targets(std::slice::from_ref(s)).into_iter().next())
                    .and_then(|t| t.owner)
                    .map(|o| o.session_id)
                    .unwrap_or_default()
            })
            .collect()
    }

    /// Compares listing number `seq` with the last one; `states[i]` is what the events of the `i`-th watched terminal's
    /// session last showed (`sessions` order), supplemented with live PTY permission/answer signals (`waits`) so
    /// hookless agents (`agy`, `codex`, `opencode`) also surface notices while watched. The sentences to post, one per
    /// change. A terminal that ended is no longer watched; one missing from the listing keeps its last state.
    pub(super) fn observe_with_waits(
        &mut self,
        seq: u64,
        list: &[SessionInfo],
        states: &[Option<&str>],
        waits: &[Signal],
    ) -> Vec<String> {
        self.seen = Some(seq);
        let mut said = Vec::new();
        for (i, w) in self.items.iter_mut().enumerate() {
            let Some(s) = list.iter().find(|s| s.id == w.id) else { continue };
            w.program = s.program.clone();
            w.title = s.title.clone();
            let wait = waits.iter().find(|sig| sig.matches(s)).map(|sig| sig.prompt.need);
            let Some(now) = activity_with_wait(s, states.get(i).copied().flatten(), wait) else { continue };
            let label = w.label();
            match (w.last, now) {
                (None, Activity::Exited(code)) => said.push(format!("{label} ya terminó{}; no queda nada que vigilar.", code_text(code))),
                (Some(prev), Activity::Exited(code)) if !matches!(prev, Activity::Exited(_)) => said.push(format!("{label} terminó{}.", code_text(code))),
                (Some(prev), Activity::Waiting(Need::Permission)) if prev != Activity::Waiting(Need::Permission) => {
                    said.push(format!("{label} espera tu permiso: /approve t-{id} lo aprueba, /deny t-{id} lo rechaza.", id = w.id));
                }
                (Some(prev), Activity::Waiting(Need::Answer)) if prev != Activity::Waiting(Need::Answer) => {
                    said.push(format!("{label} espera tu respuesta: /open t-{id} abre su terminal para responder.", id = w.id));
                }
                (Some(Activity::Working), Activity::Idle) => said.push(format!("{label} quedó en reposo tras trabajar.")),
                _ => {}
            }
            w.last = Some(now);
        }
        self.items.retain(|w| !matches!(w.last, Some(Activity::Exited(_))));
        said
    }
}

/// What the listing, live PTY waits, and events say: an ended terminal; else a live PTY wait; else the session's
/// state when its events show one; else, for a terminal with no events, its output (`idle_ms`). `None` when nothing
/// can be told.
fn activity_with_wait(
    s: &SessionInfo,
    state: Option<&str>,
    wait: Option<Need>,
) -> Option<Activity> {
    if !s.alive {
        return Some(Activity::Exited(s.exit_code));
    }
    if let Some(need) = wait {
        return Some(Activity::Waiting(need));
    }
    match state {
        Some("waiting-permission") => Some(Activity::Waiting(Need::Permission)),
        Some("waiting-answer") => Some(Activity::Waiting(Need::Answer)),
        Some("working" | "running-tool") => Some(Activity::Working),
        Some("idle" | "interrupted") => Some(Activity::Idle),
        Some(_) => None,
        None => match s.idle_ms {
            Some(ms) if ms < WORKING_MS => Some(Activity::Working),
            Some(ms) if ms >= IDLE_MS => Some(Activity::Idle),
            _ => None,
        },
    }
}

fn code_text(code: Option<i64>) -> String {
    code.map(|c| format!(" con código {c}")).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agy_terminal(idle_ms: u64) -> SessionInfo {
        SessionInfo {
            id: "ag1".into(),
            program: "agy".into(),
            title: "compile".into(),
            cwd: "C:\\work\\app".into(),
            linked_session_id: None,
            started_ms: 100,
            alive: true,
            exit_code: None,
            idle_ms: Some(idle_ms),
            agents: vec![],
        }
    }

    #[test]
    fn live_pty_wait_surfaces_approve_and_deny_for_hookless_watched_agent() {
        let mut watch = Watch::default();
        let working = agy_terminal(500);
        assert!(watch.add("ag1".into(), Some(std::slice::from_ref(&working))));
        assert!(watch.observe_with_waits(1, std::slice::from_ref(&working), &[Some("working")], &[]).is_empty());

        let waiting = agy_terminal(6_000);
        let screen: Vec<String> = include_str!("../../../../tests/fixtures/pty_wait/agy-approval.txt")
            .lines().map(str::to_owned).collect();
        let signal = Signal::for_test(&waiting, &screen);
        let notices = watch.observe_with_waits(2, std::slice::from_ref(&waiting), &[Some("working")], &[signal]);
        assert_eq!(notices, ["t-ag1 (agy · «compile») espera tu permiso: /approve t-ag1 lo aprueba, /deny t-ag1 lo rechaza."]);
        assert_eq!(watch.activity_of("ag1").as_deref(), Some("Waiting(Permission)"));
    }

    #[test]
    fn live_pty_answer_wait_surfaces_reply_notice_without_approve_or_deny() {
        let mut watch = Watch::default();
        let working = agy_terminal(500);
        assert!(watch.add("ag1".into(), Some(std::slice::from_ref(&working))));
        assert!(watch.observe_with_waits(1, std::slice::from_ref(&working), &[Some("working")], &[]).is_empty());

        let waiting = agy_terminal(6_000);
        let screen: Vec<String> = "Choose an option:\n  1. Alpha\n  2. Beta\nEnter to select"
            .lines().map(str::to_owned).collect();
        let signal = Signal::for_test(&waiting, &screen);
        assert_eq!(signal.prompt.need, Need::Answer);
        let notices = watch.observe_with_waits(2, std::slice::from_ref(&waiting), &[Some("working")], std::slice::from_ref(&signal));
        assert_eq!(notices, ["t-ag1 (agy · «compile») espera tu respuesta: /open t-ag1 abre su terminal para responder."]);
        assert!(!notices[0].contains("/approve") && !notices[0].contains("/deny"));
        assert_eq!(watch.activity_of("ag1").as_deref(), Some("Waiting(Answer)"));
        assert!(watch.observe_with_waits(3, std::slice::from_ref(&waiting), &[Some("working")], &[signal]).is_empty());
    }
}
