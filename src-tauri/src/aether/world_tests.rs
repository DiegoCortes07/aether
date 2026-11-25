use super::*;
use crate::model::{Agent, Kind};
use crate::aether::RULES;

const T0: u64 = 1_800_000_000_000;
const NOW: u64 = T0 + 600_000;

fn input<'a>(events: &'a [AgentEvent]) -> WorldInput<'a> {
    WorldInput { events, terminals: &[], programs: &[], alerts: &[], settings: AutonomySettings::default(), roots: &[], audit: &[], memory: &[], quota: "", now: NOW }
}

fn ev(session: &str, ts: u64, kind: Kind) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, session, T0 + ts, kind);
    e.project = Some("C:/w/radar".into());
    e
}

fn tool(session: &str, ts: u64, name: &str, detail: &str, call: &str) -> AgentEvent {
    let mut e = ev(session, ts, Kind::ToolStart);
    e.tool = Some(name.into());
    e.detail = Some(detail.into());
    e.call_id = Some(call.into());
    e
}

fn prompt(session: &str, ts: u64, text: &str) -> AgentEvent {
    let mut e = ev(session, ts, Kind::Prompt);
    e.text = Some(text.into());
    e
}

fn gentle(mut e: AgentEvent) -> AgentEvent { e.source = Some("gentle-shell".into()); e }

/// Gentle Shell orchestrator (agent claude) that ran bash and launched a subagent, its child Pi
/// session, and a native Claude session whose `Task` subagent is an actor inside the session.
fn scenario() -> Vec<AgentEvent> {
    let mut v = vec![
        gentle(prompt("orch1111", 1_000, "arregla el build api_key=sk-test123456789 por favor")),
        gentle(tool("orch1111", 2_000, "bash", "cargo test --lib", "c1")),
        gentle(ev("orch1111", 2_500, Kind::ToolEnd)),
        gentle(tool("orch1111", 3_000, "subagent_run", "scout the repo for flaky tests", "c2")),
        gentle(tool("orch1111", 4_000, "bash", "cargo build --release", "c3")),
    ];
    v[2].call_id = Some("c1".into());
    for e in &mut v { e.model = Some("claude-opus".into()); }
    let mut child = vec![
        gentle(prompt("chld2222", 3_500, "busca tests inestables token=ghp_abcdefghijklmnopqrstuvwxyz0123456789")),
        gentle(tool("chld2222", 3_600, "read", "src/lib.rs", "k1")),
    ];
    for e in &mut child { e.parent_session_id = Some("orch1111".into()); }
    v.extend(child);
    v.push(prompt("ntve3333", 5_000, "refactoriza el parser"));
    v.push(tool("ntve3333", 5_100, "Task", "explora los adaptadores", "t1"));
    let mut sub = tool("ntve3333", 5_200, "grep", "fn parse", "t2");
    sub.actor = Some("Explore".into());
    sub.actor_id = Some("abc123".into());
    v.push(sub);
    v
}

#[test]
fn world_nests_subagents_under_their_orchestrator_with_prompt_tool_and_activity() {
    let events = scenario();
    let w = world_text(&input(&events));
    let tree = &w[w.find("## Agents and sessions").unwrap()..];
    let (orch, child) = (tree.find("orch1111").expect("orchestrator"), tree.find("chld2222").expect("child"));
    assert!(tree.contains("ntve3333"), "native session listed");
    assert!(orch < child, "child listed after its parent:\n{tree}");
    assert!(tree[child..].contains("(subagent of orch1111") || tree[orch..child].contains("└"), "child is marked nested:\n{tree}");
    assert!(tree.contains("arregla el build"), "orchestrator prompt:\n{tree}");
    assert!(tree.contains("busca tests inestables"), "child prompt:\n{tree}");
    assert!(tree.contains("cargo build --release"), "current tool and detail:\n{tree}");
    assert!(tree.contains("subagent_run") && tree.contains("scout the repo for flaky tests"), "launched subagent:\n{tree}");
    assert!(tree.contains("cargo test --lib"), "recent activity keeps earlier tools:\n{tree}");
    assert!(tree.contains("src/lib.rs"), "child activity:\n{tree}");
    assert!(tree.contains("refactoriza el parser"), "native session:\n{tree}");
    assert!(tree.contains("Task") && tree.contains("explora los adaptadores"), "Task launch:\n{tree}");
    assert!(tree.contains("Explore") && tree.contains("abc123") && tree.contains("fn parse"), "Claude actor nested in its session:\n{tree}");
    assert!(w.chars().count() <= 9_000);
}

#[test]
fn world_prompts_are_redacted() {
    let events = scenario();
    let w = world_text(&input(&events));
    assert!(!w.contains("sk-test123456789"), "{w}");
    assert!(!w.contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789"), "{w}");
    assert!(w.contains("api_key="), "the key name stays, only the value is masked:\n{w}");
}

// Handoff dc46ac: a mission's agent is typed only AETHER's pointer to its handoff. World named that pointer, with the
// handoff's path, as the agent's prompt; it names the mission instead, and the objective is where AETHER recorded it.
#[test]
fn world_names_the_mission_of_a_handoff_prompt_never_its_path() {
    let events = vec![
        prompt("mission-agent", 595_000, r"Lee primero el handoff: C:\Users\ana\AppData\Local\agent-radar\aether/handoffs\dc46ac.md"),
        tool("mission-agent", 596_000, "Bash", "cargo test", "c1"),
        prompt("plain", 597_000, "arregla el build"),
        tool("plain", 598_000, "Bash", "npm test", "c2"),
    ];
    let w = world_text(&input(&events));
    assert!(w.contains("prompt: handoff de la misión dc46ac (su objetivo y su motivo: agent_tree y mission_status)"), "{w}");
    assert!(!w.contains("handoffs") && !w.contains("AppData") && !w.contains("Lee primero"), "{w}");
    assert!(w.contains("prompt: arregla el build"), "any other prompt is shown as before:\n{w}");
}

#[test]
fn world_says_how_many_sessions_it_cut_instead_of_dropping_them_silently() {
    let mut events = Vec::new();
    for i in 0..300u64 {
        let id = format!("sess{i:04}");
        events.push(prompt(&id, 1_000 + i, &format!("tarea larga número {i} {}", "palabra ".repeat(30))));
        events.push(tool(&id, 2_000 + i, "bash", &"cargo test ".repeat(10), &format!("c{i}")));
    }
    let w = world_text(&input(&events));
    assert!(w.chars().count() <= 9_000);
    assert!(w.contains("more") && w.contains("(+"), "truncation is announced:\n{w}");
}

#[test]
fn world_shrinks_detail_before_dropping_sessions() {
    let mut events = Vec::new();
    for i in 0..14u64 {
        let id = format!("sess{i:04}");
        events.push(prompt(&id, 1_000 + i, &format!("tarea {i} {}", "x ".repeat(120))));
        for j in 0..6 { events.push(tool(&id, 2_000 + i * 10 + j, "bash", &format!("comando {j} {}", "y".repeat(60)), &format!("c{i}-{j}"))); }
    }
    let w = world_text(&input(&events));
    for i in 0..14 { assert!(w.contains(&format!("sess{i:04}")), "session {i} dropped although shrinking would fit:\n{w}"); }
    assert!(!w.contains("more sessions not shown"), "{w}");
}

#[test]
fn world_without_events_still_says_sin_datos() {
    let w = world_text(&input(&[]));
    assert!(w.contains("sin datos"));
}

#[test]
fn rules_match_the_code_session_read_is_not_gated_by_the_investigate_switch() {
    let r = RULES;
    assert!(!r.contains("investigate switch gates it"), "stale claim");
    assert!(r.contains("session_read") && r.contains("tail"));
    assert!(r.contains("Investigar por su cuenta"), "the switch is still named, for what it really gates");
    assert!(r.contains("local search") && r.contains("terminal"), "what the switch gates");
    assert!(r.contains("World") && r.contains("recent activity") && r.contains("subagent"), "World now carries prompt, tool, subagents and activity");
    assert!(r.contains("sin datos"));
}
