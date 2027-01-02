//! Ties the agent a console started to the Radar session it became.
//!
//! The console tells the host *that* `claude` (or codex, opencode, agy) started and in which folder. Radar sees
//! the sessions through their own events. A link is made only when exactly one session fits a run and no other
//! run could claim it; anything ambiguous stays unlinked, because a link lets Radar type into that terminal.

use crate::model::{Agent, AgentEvent};
use crate::terminal::console::AgentRun;
use crate::terminal::protocol::SessionInfo;
use std::collections::{HashMap, HashSet};

fn agent_of(name: &str) -> Option<Agent> {
    match name {
        "claude" => Some(Agent::Claude),
        "codex" => Some(Agent::Codex),
        "opencode" => Some(Agent::Opencode),
        "agy" => Some(Agent::Agy),
        _ => None,
    }
}

/// An Antigravity conversation says no start of its own: its first request (step 0, `agy_session`'s event id
/// `<session>:0:content`) is where it started. Without it a native `agy` terminal was never tied to its conversation and
/// the two were listed as two sessions.
fn agy_first_request(e: &AgentEvent) -> bool {
    e.agent == Agent::Agy && e.kind == crate::model::Kind::Prompt && e.id.strip_prefix(e.session_id.as_str()) == Some(":0:content")
}

fn norm(path: &str) -> String {
    path.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

struct Seen {
    first_ts: u64,
    project: Option<String>,
    started: bool,
}

/// `(console id, Radar session id)` pairs that can be linked now.
pub fn console_links(list: &[SessionInfo], events: &[AgentEvent]) -> Vec<(String, String)> {
    // Sessions that already belong to some run (running or finished) are never offered again.
    let taken: HashSet<&str> = list.iter().flat_map(|s| {
        s.agents.iter().filter_map(|r| r.session_id.as_deref())
            .chain((s.program != crate::terminal::console::PROGRAM_SHELL).then_some(s.linked_session_id.as_deref()).flatten())
    }).collect();
    let waiting: Vec<(&SessionInfo, AgentRun)> = list.iter().filter(|s| s.alive).flat_map(|s| {
        let runs = if s.program == crate::terminal::console::PROGRAM_SHELL {
            s.agents.iter().filter(|r| r.running() && r.session_id.is_none()).cloned().collect::<Vec<_>>()
        } else if crate::terminal::protocol::native_launch_owner(s).is_some() {
            // Only the host's exact advertised native identity is eligible, never a guessed process.
            crate::terminal::protocol::native_launch_run(&s.id, &s.program, &s.cwd, s.started_ms).into_iter().collect()
        } else { Vec::new() };
        runs.into_iter().map(move |r| (s, r))
    }).collect();
    if waiting.is_empty() {
        return Vec::new();
    }

    // Top-level sessions of each agent: the first time they were seen and the folder they report.
    let mut seen: HashMap<(Agent, &str), Seen> = HashMap::new();
    for e in events {
        if e.parent_session_id.is_some() || e.actor.is_some() || e.source.as_deref() == Some("gentle-shell") || taken.contains(e.session_id.as_str()) {
            continue;
        }
        let entry = seen.entry((e.agent, e.session_id.as_str())).or_insert(Seen { first_ts: e.ts, project: None, started: false });
        entry.first_ts = entry.first_ts.min(e.ts);
        entry.started |= e.kind == crate::model::Kind::SessionStart || agy_first_request(e);
        if entry.project.is_none() {
            entry.project = e.project.clone().filter(|p| !p.trim().is_empty());
        }
    }

    let fits = |run: &AgentRun, agent: Agent, session: &(Agent, &str), require_cwd: bool| -> bool {
        let Some(s) = seen.get(session) else { return false };
        let project = s.project.as_deref().filter(|p| !p.trim().is_empty());
        let same_cwd = project.is_some_and(|p| norm(p) == norm(&run.cwd));
        session.0 == agent
            // An Antigravity conversation started in this exact worktree after the terminal opened can still be linked
            // unambiguously by its matching folder even if step 0 (`:0:content`) was missed or rotated.
            && (!require_cwd || s.started || (agent == Agent::Agy && same_cwd))
            && s.first_ts >= run.started_ms
            // An Antigravity conversation may not say its folder (its transcript has none): its start, its time and being
            // the only one that fits tie it, as for a run inside a shell.
            && project.map_or(!require_cwd || agent == Agent::Agy, |p| norm(p) == norm(&run.cwd))
    };

    let mut candidates: Vec<Vec<&str>> = Vec::new();
    for (host, run) in &waiting {
        let Some(agent) = agent_of(&run.agent) else {
            candidates.push(Vec::new());
            continue;
        };
        let mut ids: Vec<&str> = seen.keys().filter(|k| fits(run, agent, k, host.program != crate::terminal::console::PROGRAM_SHELL)).map(|k| k.1).collect();
        ids.sort_unstable();
        candidates.push(ids);
    }

    let mut out = Vec::new();
    for (i, (console, _)) in waiting.iter().enumerate() {
        let [only] = candidates[i][..] else { continue };
        // Another waiting run that could also be this session makes both ambiguous.
        let claimed_twice = candidates.iter().enumerate().any(|(j, c)| j != i && c.contains(&only));
        if !claimed_twice {
            out.push((console.id.clone(), only.to_string()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;

    fn run(agent: &str, cwd: &str, started_ms: u64) -> AgentRun {
        AgentRun { run_id: Some("test-run".into()), agent: agent.into(), cwd: cwd.into(), started_ms, ended_ms: None, session_id: None }
    }

    fn console(id: &str, runs: Vec<AgentRun>) -> SessionInfo {
        SessionInfo {
            id: id.into(), program: "shell".into(), title: id.into(), cwd: "C:\\work".into(), linked_session_id: None,
            started_ms: 1, alive: true, exit_code: None, idle_ms: None, agents: runs,
        }
    }

    fn event(agent: Agent, session: &str, project: Option<&str>, ts: u64) -> AgentEvent {
        let mut e = AgentEvent::new(agent, session, ts, Kind::Prompt);
        e.project = project.map(str::to_string);
        e
    }

    #[test]
    fn a_new_session_of_that_agent_in_that_folder_is_linked() {
        let list = [console("c1", vec![run("claude", "C:\\Work\\app", 10_000)])];
        let events = [event(Agent::Claude, "s-new", Some("c:/work/app/"), 10_500), event(Agent::Claude, "s-old", Some("C:\\Work\\app"), 1_000)];
        assert_eq!(console_links(&list, &events), vec![("c1".to_string(), "s-new".to_string())]);
    }

    #[test]
    fn sessions_that_do_not_fit_are_not_linked() {
        let list = [console("c1", vec![run("claude", "C:\\Work\\app", 10_000)])];
        // another agent, another folder, or older than the run
        let events = [
            event(Agent::Codex, "other-agent", Some("C:\\Work\\app"), 10_500),
            event(Agent::Claude, "other-folder", Some("C:\\Work\\elsewhere"), 10_500),
            event(Agent::Claude, "older", Some("C:\\Work\\app"), 2_000),
        ];
        assert!(console_links(&list, &events).is_empty());
    }

    #[test]
    fn a_session_even_one_millisecond_before_the_run_is_not_linked() {
        let list = [console("c1", vec![run("claude", "C:\\w", 10_000)])];
        let events = [event(Agent::Claude, "early", Some("C:\\w"), 9_999)];
        assert!(console_links(&list, &events).is_empty());
    }

    #[test]
    fn a_session_bound_to_a_direct_terminal_is_not_linked() {
        let mut direct = console("direct", vec![]);
        direct.program = "claude".into();
        direct.linked_session_id = Some("already-bound".into());
        let list = [console("c1", vec![run("claude", "C:\\w", 10_000)]), direct];
        let events = [event(Agent::Claude, "already-bound", Some("C:\\w"), 10_001)];
        assert!(console_links(&list, &events).is_empty());
    }

    #[test]
    fn agents_without_a_folder_match_on_time_alone() {
        let list = [console("c1", vec![run("agy", "C:\\Work\\app", 10_000)])];
        let events = [event(Agent::Agy, "agy:conv", None, 10_100)];
        assert_eq!(console_links(&list, &events), vec![("c1".to_string(), "agy:conv".to_string())]);
    }

    /// odd/tasks/subagents-and-attention-states.md (user, 2026-12-05): «habia un bug con agy, se creaban 2 sesiones, cuando
    /// en realidad solo era 1». An `agy` terminal Aether launched is tied to the conversation that started in it.
    #[test]
    fn a_native_agy_terminal_is_linked_to_the_conversation_that_started_in_it() {
        let mut agy = console("t1", vec![crate::terminal::protocol::native_launch_run("t1", "agy", "C:/Work/app", 10_000).unwrap()]);
        agy.program = "agy".into();
        agy.cwd = "C:/Work/app".into();
        agy.started_ms = 10_000;
        // The conversation's first request, as the AGY parser reads it from the transcript.
        let first = r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"<USER_REQUEST>\nhola\n</USER_REQUEST>"}"#;
        let start = crate::agy_session::AgyParser::new("conv").parse_line(first, 10_100, false).remove(0);
        assert_eq!((start.kind, start.session_id.as_str()), (Kind::Prompt, "agy:conv"));
        assert_eq!(console_links(&[agy.clone()], &[start.clone()]), vec![("t1".to_string(), "agy:conv".to_string())]);
        // Without its first request (a later one) it is not tied, nor when it says another folder, nor a conversation older
        // than the terminal.
        assert!(console_links(&[agy.clone()], &[event(Agent::Agy, "agy:conv", None, 10_100)]).is_empty());
        let mut elsewhere = start.clone();
        elsewhere.project = Some("C:/Other".into());
        assert!(console_links(&[agy.clone()], &[elsewhere]).is_empty());
        let mut older = start;
        older.ts = 9_000;
        assert!(console_links(&[agy.clone()], &[older]).is_empty());
        // Fallback: if step 0 was missed, an unlinked AGY session whose reported folder matches the terminal's worktree
        // and started after the terminal opened still links uniquely (while another folder or ambiguous pairs do not).
        assert_eq!(
            console_links(&[agy.clone()], &[event(Agent::Agy, "agy:conv-late", Some("c:\\work\\app\\"), 10_500)]),
            vec![("t1".to_string(), "agy:conv-late".to_string())]
        );
        assert!(console_links(&[agy], &[
            event(Agent::Agy, "agy:conv-a", Some("C:/Work/app"), 10_500),
            event(Agent::Agy, "agy:conv-b", Some("C:/Work/app"), 10_600),
        ]).is_empty());
    }

    #[test]
    fn two_candidate_sessions_or_two_runs_for_one_session_stay_unlinked() {
        let events = [event(Agent::Claude, "a", Some("C:\\w"), 10_100), event(Agent::Claude, "b", Some("C:\\w"), 10_200)];
        assert!(console_links(&[console("c1", vec![run("claude", "C:\\w", 10_000)])], &events).is_empty(), "two sessions fit one run");
        let one = [event(Agent::Claude, "a", Some("C:\\w"), 10_100)];
        let two_consoles = [console("c1", vec![run("claude", "C:\\w", 10_000)]), console("c2", vec![run("claude", "C:\\w", 10_050)])];
        assert!(console_links(&two_consoles, &one).is_empty(), "one session fits two runs");
        // a different folder separates them again
        let apart = [console("c1", vec![run("claude", "C:\\w", 10_000)]), console("c2", vec![run("claude", "C:\\other", 10_050)])];
        assert_eq!(console_links(&apart, &one), vec![("c1".to_string(), "a".to_string())]);
    }

    #[test]
    fn linked_ended_or_hosted_elsewhere_never_link_again() {
        let mut taken = run("claude", "C:\\w", 5_000);
        taken.session_id = Some("a".into());
        taken.ended_ms = Some(9_000);
        let list = [console("c1", vec![taken, run("claude", "C:\\w", 10_000)])];
        let events = [event(Agent::Claude, "a", Some("C:\\w"), 10_100)];
        assert!(console_links(&list, &events).is_empty(), "a session of an earlier run is not reused");
        let mut done = run("claude", "C:\\w", 10_000);
        done.ended_ms = Some(11_000);
        assert!(console_links(&[console("c1", vec![done])], &events).is_empty(), "a finished run has nothing to link");
        let mut exited = console("c1", vec![run("claude", "C:\\w", 10_000)]);
        exited.alive = false;
        assert!(console_links(&[exited], &events).is_empty());
    }

    #[test]
    fn sub_agents_and_gentle_shell_sessions_are_not_candidates() {
        let list = [console("c1", vec![run("claude", "C:\\w", 10_000)])];
        let mut child = event(Agent::Claude, "child", Some("C:\\w"), 10_100);
        child.parent_session_id = Some("parent".into());
        let mut actor = event(Agent::Claude, "actor", Some("C:\\w"), 10_100);
        actor.actor = Some("Explore".into());
        let mut gentle = event(Agent::Claude, "gentle", Some("C:\\w"), 10_100);
        gentle.source = Some("gentle-shell".into());
        assert!(console_links(&list, &[child, actor, gentle]).is_empty());
    }
}
