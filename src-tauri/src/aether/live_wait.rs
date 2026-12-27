//! Ephemeral evidence from the current drawing, not events. A dialog disappearing
//! cannot grant permission, resolve a hook, prove a turn ended or authorize input.
use crate::assistant::actions::{echo::drawn_end, safe_id, Terminals};
use crate::pty_wait;
use crate::terminal::protocol::SessionInfo;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Need { Permission, Answer }

impl Need {
    pub(crate) fn state(self) -> &'static str {
        match self { Self::Permission => "waiting-permission", Self::Answer => "waiting-answer" }
    }

    pub(crate) fn badge(self) -> &'static str {
        match self { Self::Permission => "permiso · PTY", Self::Answer => "respuesta · PTY" }
    }

    pub(super) fn inferred(self) -> &'static str {
        match self { Self::Permission => "waiting-permission (inferred_pty)", Self::Answer => "waiting-answer (inferred_pty)" }
    }

    pub(crate) fn label(self) -> &'static str {
        match self { Self::Permission => "permiso", Self::Answer => "respuesta" }
    }
}

/// Never put terminal text in background notices or carry it into another poll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Prompt {
    pub need: Need,
    fingerprint: u64,
}

pub(super) fn current<'a>(program: &str, rows: &'a [String]) -> &'a [String] {
    let rows = super::first_task::current_input(program, drawn_end(rows));
    pty_wait::after_composer(&rows[rows.len().saturating_sub(20)..])
}

pub(super) fn detect(program: &str, rows: &[String]) -> Option<Prompt> {
    pty_wait::agent_of(program)?;
    let rows = current(program, rows);
    if rows.is_empty() { return None; }
    let need = if super::screen_prompt::question(rows).is_some() || pty_wait::permission_line(rows, true).is_some() {
        Need::Permission
    } else if answer_dialog(rows) {
        Need::Answer
    } else {
        return None;
    };
    // The question/options, not blank padding or the whole scrollback.
    let mut id = std::collections::hash_map::DefaultHasher::new();
    for row in rows.iter().rev().map(|s| s.trim()).filter(|s| !s.is_empty()).take(8) {
        row.hash(&mut id);
    }
    Some(Prompt { need, fingerprint: id.finish() })
}

fn answer_dialog(rows: &[String]) -> bool {
    // The host can lose spaces. Require a question/choice AND the controls
    // for a reply; neither prose nor a numbered list is a modal by itself.
    let lines: Vec<String> = rows.iter().map(|s| s.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect()).collect();
    let controls = lines.iter().rev().take(4).any(|s| {
        ["entertoconfirm", "entertoselect", "entertosubmit", "entertoanswer", "enterconfirm",
         "enterselect", "entersubmit", "enterparaconfirmar", "enterparaseleccionar"]
            .iter().any(|word| s.contains(word))
    });
    controls && lines.iter().any(|s| {
        s.contains('?') && !s.starts_with("?for") ||
        ["chooseanoption", "selectanoption", "typeyouranswer", "enteryouranswer", "eligeunaopción", "escribeturespuesta"]
            .iter().any(|word| s.contains(word))
    })
}

/// Bind a reading to a particular host process and (for shells) foreground
/// run. An unlinked host is a valid target for observation, never for typing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Source {
    pub hosted: String,
    pub agent: String,
    pub linked: Option<String>,
    started: u64,
    run: Option<(u64, Option<String>)>,
}

impl Source {
    fn of(s: &SessionInfo) -> Option<Self> {
        if !s.alive || !safe_id(&s.id) { return None; }
        let (agent, linked, run) = if s.program == crate::terminal::console::PROGRAM_SHELL {
            let r = s.agents.iter().rev().find(|a| a.running())?;
            (&r.agent, &r.session_id, Some((r.started_ms, r.run_id.clone())))
        } else {
            (&s.program, &s.linked_session_id, None)
        };
        pty_wait::agent_of(agent)?;
        Some(Self {
            hosted: s.id.clone(), agent: agent.clone(), started: s.started_ms, run,
            linked: linked.clone().filter(|id| !id.is_empty()),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Signal {
    pub source: Source,
    pub prompt: Prompt,
}

impl Signal {
    pub(crate) fn matches(&self, s: &SessionInfo) -> bool {
        self.source.hosted == s.id && s.idle_ms.is_none_or(|idle| idle >= pty_wait::MIN_IDLE_MS)
            && Source::of(s).as_ref() == Some(&self.source)
    }

    #[cfg(test)]
    pub(crate) fn for_test(host: &SessionInfo, rows: &[String]) -> Self {
        let source = Source::of(host).unwrap();
        Self { prompt: detect(&source.agent, rows).unwrap(), source }
    }
}

/// Only a unique live binding may supplement a transcript. A native wait
/// remains native. Never project a provider's own terminal onto a Pi session.
pub(super) fn for_session(waits: &[Signal], row: &crate::assistant::SessionRow) -> Option<Need> {
    if row.source.as_deref() == Some(crate::pi_session::SOURCE) || row.state == "waiting-permission" { return None; }
    let mut found = waits.iter().filter(|w| w.source.linked.as_deref() == Some(row.id.as_str()) && w.source.agent == row.agent);
    let one = found.next()?;
    found.next().is_none().then_some(one.prompt.need)
}

// One bounded round-robin batch on the discovery worker. No terminal RPC,
// event-ring clone or dialog parsing on the UI or model turn.
const PROBES: usize = 8;
const MAX_AGE: Duration = Duration::from_secs(24);

struct Candidate { source: Source, timed: bool }

fn eligible(terminals: &[SessionInfo], idle: u64) -> Vec<Candidate> {
    terminals.iter().filter(|s| !s.idle_ms.is_some_and(|ms| ms < idle))
        .filter(|s| terminals.iter().filter(|t| t.id == s.id).count() == 1)
        .filter_map(|s| Some(Candidate { source: Source::of(s)?, timed: s.idle_ms.is_some() }))
        .collect()
}

struct Sample { signal: Signal, since: Instant, seen: Instant, confirmed: bool }

#[derive(Default)]
pub(super) struct Reader { samples: Vec<Sample>, next: usize }

impl Reader {
    pub(super) fn read(&mut self, assistant: &super::Assistant, term: &dyn Terminals, terminals: &[SessionInfo]) -> Vec<Signal> {
        let idle = pty_wait::idle_ms();
        let mut candidates = eligible(terminals, idle);
        let ids = candidates.iter().filter_map(|c| c.source.linked.as_deref()).collect();
        let latest = assistant.identities(&ids);
        let now = crate::collector::now_ms();
        candidates.retain(|c| {
            let recent = c.source.linked.as_ref().and_then(|id| latest.get(id))
                .is_some_and(|e| now.saturating_sub(e.last_ts) < idle);
            !recent && terminals.iter().any(|s| s.id == c.source.hosted && assistant.visible_terminal(s))
        });
        self.scan(&candidates, Instant::now(), idle, |id| term.screen(id).ok())
    }

    fn scan(&mut self, candidates: &[Candidate], now: Instant, idle: u64,
            mut screen: impl FnMut(&str) -> Option<Vec<String>>) -> Vec<Signal> {
        self.samples.retain(|s| now.saturating_duration_since(s.seen) <= MAX_AGE
            && candidates.iter().any(|c| c.source == s.signal.source));
        let started = Instant::now();
        for _ in 0..PROBES.min(candidates.len()) {
            let c = &candidates[self.next % candidates.len()];
            self.next = (self.next + 1) % candidates.len();
            let previous = self.samples.iter().position(|s| s.signal.source == c.source).map(|i| self.samples.swap_remove(i));
            // Never fall back to scrollback. An unavailable screen is not a
            // current signal, much less a PermissionResolved event.
            if let Some(prompt) = screen(&c.source.hosted).and_then(|rows| detect(&c.source.agent, &rows)) {
                let since = previous.filter(|s| s.signal.prompt == prompt).map_or(now, |s| s.since);
                let confirmed = c.timed || now.saturating_duration_since(since) >= Duration::from_millis(idle);
                self.samples.push(Sample { signal: Signal { source: c.source.clone(), prompt }, since, seen: now, confirmed });
            }
            if started.elapsed() >= Duration::from_millis(250) { break; }
        }
        let mut waits: Vec<_> = self.samples.iter().filter(|s| s.confirmed).map(|s| s.signal.clone()).collect();
        waits.sort_by(|a, b| a.source.hosted.cmp(&b.source.hosted));
        waits
    }
}

#[cfg(test)]
mod tests;
