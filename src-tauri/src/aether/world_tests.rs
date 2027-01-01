use super::*;
use crate::model::{Agent, Kind};
use crate::aether::RULES;

const T0: u64 = 1_800_000_000_000;
const NOW: u64 = T0 + 600_000;

fn input<'a>(events: &'a [AgentEvent]) -> WorldInput<'a> {
    WorldInput { events, terminals: &[], programs: &[], alerts: &[], settings: AutonomySettings::default(), freedom: None, roots: &[], audit: &[], memory: &[], quota: "", now: NOW }
}

fn ev(session: &str, ts: u64, kind: Kind) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, session, T0 + ts, kind);
    e.project = Some("C:/w/radar".into());
    e
}

#[test]
fn live_host_waits_are_explicitly_inferred_even_without_recent_transcript_events() {
    use crate::aether::live_wait::Signal;
    let mut e = ev("linked", 5, Kind::Prompt);
    e.agent = Agent::Codex;
    let events = [e];
    let host = crate::terminal::protocol::SessionInfo {
        linked_session_id: Some("linked".into()), id: "first".into(), program: "codex".into(),
        title: String::new(), cwd: "C:/w/radar".into(), started_ms: T0,
        alive: true, exit_code: None, idle_ms: Some(30_000), agents: vec![],
    };
    let other = crate::terminal::protocol::SessionInfo { id: "second".into(), linked_session_id: None, ..host.clone() };
    let waits = [
        Signal::for_test(&host, &["SECRET selection?".into(), "Enter to select".into()]),
        Signal::for_test(&other, &["Allow? (y/n)".into()]),
    ];
    let terminals = [host, other];
    let w = WorldInput { terminals: &terminals, ..input(&events) };
    let text = world_with_waits(&w, &waits);
    assert!(text.lines().any(|s| s.contains("[id: linked]") && s.contains("waiting-answer (inferred_pty)")), "{text}");
    assert!(text.lines().any(|s| s.contains("t-second") && s.contains("waiting-permission (inferred_pty)")), "{text}");
    assert!(!text.contains("SECRET"));
    assert!(!world_text(&w).contains("inferred_pty"));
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

#[test]
fn event_freshness_is_not_the_age_of_host_discovery_or_of_an_empty_poll() {
    use crate::store::MirrorProgress;
    let live = MirrorProgress { live: true, last_ok_ms: Some(NOW), behind: 0 };
    let old = [ev("older", 0, Kind::Prompt)];
    let pulse = event_pulse(&old, NOW, Some(live));
    assert!(pulse.contains("mirror: caught up") && pulse.contains("stale") && pulse.contains(&fmt_utc(T0)), "{pulse}");
    let mut metadata = gentle(ev("older", 599_000, Kind::Message));
    metadata.id = "pi-retained:older".into();
    assert_eq!(event_pulse(&[old[0].clone(), metadata], NOW, Some(live)), pulse);
    let latest = [ev("now", 599_000, Kind::Prompt), ev("older", 0, Kind::Prompt)];
    let recent = event_pulse(&latest, NOW, Some(live));
    assert!(recent.contains(&fmt_utc(NOW - 1_000)) && recent.contains("recent"), "{recent}");
    for lost in [MirrorProgress { live: false, ..live }, MirrorProgress { last_ok_ms: Some(T0), ..live }] {
        assert!(event_pulse(&latest, NOW, Some(lost)).contains("mirror: stale"));
    }
    assert!(event_pulse(&latest, NOW, Some(MirrorProgress { behind: 9, ..live })).contains("9 pending"));
    assert!(event_pulse(&[], NOW, None).contains("sin datos"));
}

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
fn days_old_gentle_turns_and_permission_requests_are_not_present_activity() {
    let mut actor = tool("parent00", 5_000, "Read", "notes", "c");
    actor.actor_id = Some("child00".into());
    let events = vec![
        gentle(prompt("gentle11", 1_000, "old task")),
        gentle(tool("gentle19", 2_000, "bash", "cargo test", "c1")),
        ev("wait0001", 3_000, Kind::PermissionRequest),
        ev("ended001", 4_000, Kind::SessionEnd),
        actor,
    ];
    let mut late = input(&events);
    late.now += 8 * 24 * 60 * 60_000;
    let w = world_text(&late);
    for id in ["gentle11", "gentle19", "wait0001", "child00"] {
        let row = w.lines().find(|s| s.contains(id)).unwrap();
        assert!(row.contains("observation_lost"), "{row}");
    }
    assert!(w.lines().any(|s| s.contains("ended001") && s.contains("· ended ·")), "{w}");
    assert!(!w.contains("Waiting at their own permission prompt"), "{w}");
    let fresh = world_text(&input(&events));
    assert!(fresh.contains("Waiting at their own permission prompt"), "{fresh}");
    assert!(fresh.lines().any(|s| s.contains("gentle19") && s.contains("running-tool")));
}

#[test]
fn a_gentle_childs_lineage_is_neither_activity_nor_a_second_claude_actor() {
    let root = gentle(prompt("owner000", 1_000, "old parent"));
    let mut child = gentle(tool("child007", 2_000, "bash", "cargo check", "a"));
    child.actor = Some("worker".into());
    child.actor_id = Some("task123".into());
    child.parent_session_id = Some(root.session_id.clone());
    let mut linked = gentle(ev("child007", 3_000, Kind::SessionStart));
    linked.actor = child.actor.clone();
    linked.actor_id = child.actor_id.clone();
    linked.parent_session_id = child.parent_session_id.clone();
    linked.id = "pi-lineage:child007:task123".into();
    linked.ts = NOW + assistant::LIVE_WINDOW_MS;
    for events in [[root.clone(), linked.clone(), child.clone()], [root, child, linked]] {
        let mut w = input(&events);
        w.now = NOW + assistant::LIVE_WINDOW_MS;
        let view = world_text(&w);
        assert!(view.lines().any(|s| s.contains("child007") && s.contains("observation_lost")), "{view}");
        assert!(!view.contains("Claude subagent of") && !view.contains("· working ·"), "{view}");
        let active = world_text(&input(&events));
        assert!(active.lines().any(|s| s.contains("child007") && s.contains("running-tool")), "{active}");
        assert!(!active.contains("Claude subagent of"), "{active}");
    }
}

#[test]
fn the_newest_child_and_other_live_roots_survive_an_oversized_family() {
    let mut events = vec![prompt("root0000", 1, "root"), prompt("active02", 590_000, "also live")];
    for i in 0..130 {
        let mut child = prompt(&format!("kid{i:05}"), 100 + i, "child");
        child.parent_session_id = Some("root0000".into());
        events.push(child);
    }
    let mut recent = prompt("newest01", 599_000, "newest");
    recent.parent_session_id = Some("root0000".into());
    events.push(recent);
    let w = world_text(&input(&events));
    let tree = w.split("## Agents and sessions").nth(1).unwrap().split("\n\n").next().unwrap();
    assert!(tree.contains("more sessions not shown") && tree.chars().count() <= TREE_CHARS, "{tree}");
    assert!(tree.find("root0000").unwrap() < tree.find("newest01").unwrap());
    assert!(tree.find("newest01").unwrap() < tree.find("active02").unwrap());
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

fn thought(session: &str, ts: u64, text: &str) -> AgentEvent {
    let mut e = ev(session, ts, Kind::Reasoning);
    e.text = Some(text.into());
    e
}

#[test]
fn a_live_session_shows_its_thinking_and_an_ended_or_stale_one_does_not() {
    let events = vec![
        prompt("live1111", 595_000, "arregla el build"),
        thought("live1111", 596_000, "voy a leer primero el parser"),
        prompt("done2222", 595_000, "otra tarea"),
        thought("done2222", 596_000, "pensamiento de sesión terminada"),
        ev("done2222", 597_000, Kind::SessionEnd),
    ];
    let w = world_text(&input(&events));
    assert!(w.contains("  thinking: voy a leer primero el parser\n"), "{w}");
    assert!(!w.contains("sesión terminada"), "{w}");
    // Stale: the last event is older than the live window.
    let stale = vec![prompt("old33333", 1_000, "tarea vieja"), thought("old33333", 2_000, "pensamiento de sesión inactiva")];
    let mut late = input(&stale);
    late.now = T0 + 3 * 60 * 60 * 1000;
    let w_stale = world_text(&late);
    assert!(w_stale.contains("old33333") && !w_stale.contains("thinking:") && !w_stale.contains("inactiva"), "{w_stale}");
    // A new prompt closes the previous thought.
    let mut next = events.clone();
    next.push(prompt("live1111", 598_000, "ahora otra cosa"));
    assert!(!world_text(&input(&next)).contains("thinking:"));
    // The latest thought wins.
    next.push(thought("live1111", 599_000, "segundo pensamiento"));
    let w = world_text(&input(&next));
    assert!(w.contains("thinking: segundo pensamiento") && !w.contains("leer primero"), "{w}");
}

#[test]
fn without_reasoning_events_the_world_is_unchanged() {
    let events = scenario();
    assert!(!world_text(&input(&events)).contains("thinking:"));
}

fn busy_world(sessions: u64, with_thinking: bool) -> Vec<AgentEvent> {
    let mut events = Vec::new();
    for i in 0..sessions {
        let id = format!("sess{i:04}");
        events.push(prompt(&id, 590_000 + i, &format!("tarea {i} {}", "x ".repeat(120))));
        for j in 0..6 { events.push(tool(&id, 591_000 + i * 10 + j, "bash", &format!("comando {j} {}", "y".repeat(60)), &format!("c{i}-{j}"))); }
        if with_thinking { events.push(thought(&id, 592_000 + i, &format!("pensando {i} {}", "z ".repeat(400)))); }
    }
    events
}

#[test]
fn thinking_degrades_first_and_never_displaces_sessions_or_budgets() {
    for sessions in [3u64, 8, 14, 40, 300] {
        let plain = world_text(&input(&busy_world(sessions, false)));
        let thinking = world_text(&input(&busy_world(sessions, true)));
        assert!(thinking.chars().count() <= 9_000, "{sessions}: world over budget");
        let tree = |w: &str| { let a = w.find("## Agents and sessions").unwrap(); w[a..].split("\n\n").next().unwrap().to_owned() };
        assert!(tree(&thinking).chars().count() <= 5_000, "{sessions}: tree over budget");
        let listed = |w: &str| (0..sessions).filter(|i| w.contains(&format!("sess{i:04}"))).count();
        assert_eq!(listed(&thinking), listed(&plain), "{sessions}: thinking changed which sessions are listed");
        assert_eq!(thinking.contains("more sessions not shown"), plain.contains("more sessions not shown"), "{sessions}");
    }
    // Few sessions: thinking is shown, bounded to the first level's cap.
    let few = world_text(&input(&busy_world(2, true)));
    let thinking = few.lines().find(|l| l.contains("thinking: ")).expect("thinking line");
    assert!(thinking.trim_start().chars().count() <= "thinking: ".len() + 200, "{thinking}");
    // Pressure: the thinking line is shortened or dropped while every prompt keeps its full 200-char level.
    let tight = world_text(&input(&busy_world(14, true)));
    let plain = world_text(&input(&busy_world(14, false)));
    let prompt_len = |w: &str| w.lines().filter(|l| l.trim_start().starts_with("prompt: ")).map(|l| l.chars().count()).max().unwrap_or(0);
    assert_eq!(prompt_len(&tight), prompt_len(&plain), "thinking must be shed before the prompt shrinks");
    let widest = |w: &str| w.lines().filter(|l| l.trim_start().starts_with("thinking: ")).map(|l| l.chars().count()).max().unwrap_or(0);
    assert!(widest(&tight) <= widest(&few), "thinking only shrinks under pressure");
}

#[test]
fn thinking_masks_secrets_and_excludes_redacted_content_end_to_end() {
    let secret = "sk-ant-api03-AbCdEf0123456789AbCdEf0123456789";
    let record = serde_json::json!({"type":"assistant","sessionId":"live1111","cwd":"C:/w/radar","message":{"model":"m","content":[
        {"type":"thinking","thinking":format!("**Plan** probar con {secret} luego leer"),"signature":"SIGNATURE-OPAQUE-1"},
        {"type":"redacted_thinking","data":"REDACTED-OPAQUE-2"}]}}).to_string();
    let mut events = crate::transcript::parse_line(&serde_json::json!({"type":"api-request","sessionId":"live1111","params":{"model":"m"}}).to_string(), T0 + 595_000, true);
    events.extend(crate::transcript::parse_line(&record, T0 + 596_000, true));
    assert!(events.iter().any(|e| e.kind == Kind::Reasoning));
    let w = world_text(&input(&events));
    assert!(w.contains("thinking: Plan probar con "), "{w}");
    for forbidden in ["AbCdEf0123456789", "SIGNATURE-OPAQUE", "REDACTED-OPAQUE", "**"] {
        assert!(!w.contains(forbidden), "{forbidden} leaked:\n{w}");
    }
    // Text capture off: no reasoning event, so nothing to show.
    let off = crate::transcript::parse_line(&record, T0 + 596_000, false);
    assert!(!world_text(&input(&off)).contains("thinking:"));
}

/// Handoff 7c5cdf block 3 (independent verification probe): the old ladder is intact; thinking only adds two rungs on top.
#[test]
fn the_ladder_keeps_the_old_level_zero_until_thinking_is_gone() {
    for l in &LEVELS[..3] {
        assert_eq!((l.prompt, l.now, l.launched, l.recent, l.body), (200, 120, (4, 100), (5, 80), true));
    }
    assert_eq!((LEVELS[0].thinking, LEVELS[1].thinking, LEVELS[2].thinking), (200, 80, 0), "thinking is gone before any prompt shrinks");
    assert!(LEVELS[3..].iter().all(|l| l.thinking == 0));
    assert_eq!((LEVELS[3].prompt, LEVELS[4].prompt, LEVELS[5].prompt, LEVELS[5].body), (120, 80, 0, false), "the old ladder still starts and ends where it did");
}

#[test]
fn a_forged_pulse_cannot_break_the_world_line() {
    let events = vec![prompt("live1111", 595_000, "tarea"), thought("live1111", 596_000, "uno\ndos\u{1b}[2J tres")];
    let w = world_text(&input(&events));
    assert!(w.contains("thinking: uno dos"), "{w}");
    assert!(!w.lines().any(|l| l.trim_start().starts_with("thinking:") && l.contains('\u{1b}')), "one clean line: {w}");
}

// odd/tasks/aether-c2-observability-parity.md S2/S7: the full matrix is on demand in source_coverage; the World carries only the Gentle Shell quota line.
#[test]
fn world_without_gentle_shell_sessions_has_no_coverage_section() {
    let w = world_text(&input(&[]));
    assert!(!w.contains("## Cobertura") && !w.contains("permiso en vivo") && !w.contains("Gentle Shell:"), "{w}");
    assert!(w.contains("per-harness live coverage"), "{w}");
}

#[test]
fn world_says_whose_quota_gentle_shell_sessions_use() {
    let events = scenario();
    let w = world_text(&input(&events));
    assert!(w.contains("Gentle Shell: usa la cuota de Claude Code"), "{w}");
    assert!(!w.contains("permiso en vivo"), "the matrix is not in the World: {w}");
}

#[test]
fn world_open_alerts_carry_the_stalled_caveat_of_a_harness_without_permission_signal() {
    use crate::monitor::{Alert, AlertKind, AlertState};
    let alert = |agent: &str, kind| Alert { id: format!("{agent}:1"), kind, state: AlertState::Open, ts: NOW, agent: agent.into(), sessions: vec!["s1".into()], project: None, subject: "Bash".into(), count: None };
    let alerts = [alert("codex", AlertKind::StalledSession), alert("claude", AlertKind::StalledSession)];
    let mut w = input(&[]);
    w.alerts = &alerts;
    let text = world_text(&w);
    let open = &text[text.find("## Open alerts").unwrap()..];
    assert_eq!(open.matches("no se puede descartar una aprobación pendiente").count(), 1, "{open}");
}

#[test]
fn world_places_alerts_and_project_memory_above_agents_and_reports_overflows_and_truncation_honestly() {
    use crate::monitor::{Alert, AlertKind, AlertState};
    use crate::persistence::ProjectMemory;
    use crate::terminal::protocol::SessionInfo;

    let alerts: Vec<Alert> = (0..10)
        .map(|i| Alert {
            id: format!("alert-{i}"),
            kind: AlertKind::UnattendedBlock,
            state: AlertState::Open,
            ts: NOW - i as u64 * 1000,
            agent: "claude".into(),
            sessions: vec![format!("sess-{i:02}")],
            project: None,
            subject: format!("cmd-{i}"),
            count: None,
        })
        .collect();
    let memories: Vec<ProjectMemory> = (0..7)
        .map(|i| ProjectMemory {
            project_key: format!("C:/work/project-{i:02}"),
            summary: format!("Summary for project-{i:02}"),
            learnings: vec![],
            difficulties: vec![],
            updated_at: NOW - i as u64,
        })
        .collect();
    let terminals: Vec<SessionInfo> = (0..15)
        .map(|i| SessionInfo {
            id: format!("term{i:02}"),
            program: "claude".into(),
            title: format!("t{i}"),
            cwd: format!("C:/work/project-{:02}", i % 7),
            linked_session_id: None,
            started_ms: T0 + i as u64,
            alive: true,
            exit_code: None,
            idle_ms: None,
            agents: vec![],
        })
        .collect();
    let events: Vec<AgentEvent> = (0..20u64)
        .map(|i| {
            let mut e = prompt(&format!("agent-{i:02}"), 590_000 + i, &format!("work item {i}"));
            e.project = Some(format!("C:/work/project-{:02}", i % 7));
            e
        })
        .collect();

    let mut w = input(&events);
    w.alerts = &alerts;
    w.memory = &memories;
    w.terminals = &terminals;
    let rendered = world_text(&w);
    let pos_alerts = rendered.find("## Open alerts").expect("open alerts section");
    let pos_mem = rendered.find("## Remembered about projects").expect("remembered projects section");
    let pos_agents = rendered.find("## Agents and sessions").expect("agents section");
    assert!(pos_alerts < pos_agents, "Open alerts must appear above Agents and sessions:\n{rendered}");
    assert!(pos_mem < pos_agents, "Remembered about projects must appear above Agents and sessions:\n{rendered}");
    assert!(rendered.contains("(+2 more open alerts not shown)"), "{rendered}");
    assert!(rendered.contains("project-04") && !rendered.contains("project-05: Summary"), "5 projects shown:\n{rendered}");
    assert!(rendered.contains("(+2 more remembered projects not shown)"), "{rendered}");
    assert!(rendered.contains("(+3 more hosted terminals not shown)"), "{rendered}");
    assert!(rendered.chars().count() <= WORLD_CHARS);
    assert!(!rendered.contains("[World truncated:"), "normal 20-agent world should fit without top-level truncation:\n{rendered}");

    // Oversized world (long roots + huge quota + 20 agents) hits WORLD_CHARS and replaces silent `…`
    // with an explicit truncation notice while preserving top alerts & remembered projects.
    let big_roots: Vec<String> = (0..40).map(|i| format!("C:/workspace/very-long-root-folder-name-number-{i:02}/nested/subproject")).collect();
    let big_quota = format!("## Quota\n{}\n", "quota-detail ".repeat(350));
    w.roots = &big_roots;
    w.quota = &big_quota;
    let truncated = world_text(&w);
    assert!(truncated.chars().count() <= WORLD_CHARS, "len={}", truncated.chars().count());
    assert!(truncated.contains("[World truncated: limit reached;"), "explicit truncation notice required:\n{truncated}");
    assert!(truncated.contains("## Open alerts") && truncated.contains("## Remembered about projects"), "priority sections survive truncation:\n{truncated}");
}

#[test]
fn world_orders_static_then_semi_stable_then_volatile_tail_for_kv_stability() {
    use crate::monitor::{Alert, AlertKind, AlertState};
    use crate::persistence::ProjectMemory;
    let events = vec![prompt("kv111111", 590_000, "check kv cache")];
    let alerts = [Alert {
        id: "a1".into(), kind: AlertKind::UnattendedBlock, state: AlertState::Open,
        ts: NOW, agent: "claude".into(), sessions: vec!["kv111111".into()],
        project: None, subject: "Bash".into(), count: None,
    }];
    let mem = [ProjectMemory {
        project_key: "C:/w/radar".into(), summary: "Radar workspace".into(),
        learnings: vec![], difficulties: vec![], updated_at: NOW,
    }];
    let roots = ["C:/w/radar".to_owned()];
    let quota = "## Quota\nCodex · 5 hours: 10% usado\n";
    let mut w1 = input(&events);
    w1.alerts = &alerts;
    w1.memory = &mem;
    w1.roots = &roots;
    w1.quota = quota;
    let mut w2 = input(&events);
    w2.now = NOW + 5_000;
    w2.alerts = &alerts;
    w2.memory = &mem;
    w2.roots = &roots;
    w2.quota = quota;

    let a = world_text(&w1);
    let b = world_text(&w2);
    let positions = [
        a.find("## What you may do alone").unwrap(),
        a.find("## Working roots").unwrap(),
        a.find("## Programs you can start").unwrap(),
        a.find("## Observation limits").unwrap(),
        a.find("## Remembered about projects").unwrap(),
        a.find("## Open alerts").unwrap(),
        a.find("## Agents and sessions").unwrap(),
        a.find("## Terminals Radar hosts").unwrap(),
        a.find("## What you did recently").unwrap(),
        a.find("## Quota").unwrap(),
        a.find("## Now\n").unwrap(),
    ];
    for pair in positions.windows(2) {
        assert!(pair[0] < pair[1], "unexpected world section order {positions:?}:\n{a}");
    }
    let (prefix_a, _) = a.split_once("## Now\n").unwrap();
    let (prefix_b, _) = b.split_once("## Now\n").unwrap();
    assert_eq!(prefix_a, prefix_b, "everything before trailing ## Now must stay byte-identical across turns");
}

#[test]
fn world_tuned_inlines_mission_objective_linked_terminal_edited_files_and_delta_boilerplate() {
    use crate::terminal::protocol::SessionInfo;
    let events = vec![
        prompt("mission-agent", 595_000, r"Lee primero el handoff: C:\Users\ana\AppData\Local\agent-radar\aether/handoffs\dc46ac.md"),
        tool("mission-agent", 596_000, "Edit", "C:/work/aether/src/aether/world.rs", "e1"),
        tool("mission-agent", 597_000, "write_file", "C:/work/aether/src/aether/quota.rs", "e2"),
    ];
    let term = SessionInfo {
        id: "term9".into(), program: "claude".into(), title: "m".into(), cwd: "C:/w/radar".into(),
        linked_session_id: Some("mission-agent".into()), started_ms: T0, alive: true,
        exit_code: None, idle_ms: None, agents: vec![],
    };
    let terminals = [term];
    let roots = ["C:/w/radar".to_owned()];
    let mut w = input(&events);
    w.terminals = &terminals;
    w.roots = &roots;
    let hints = [WorldMissionHint {
        id: "dc46ac".into(),
        slug: "fix-kv".into(),
        objective: "Stabilize prompt cache prefixes across turns".into(),
    }];

    let full = world_with_events_and_rows_tuned(&w, &[], None, &Ambient::Overview, &hints, false);
    assert!(full.contains("prompt: misión fix-kv (dc46ac): Stabilize prompt cache prefixes across turns"), "{full}");
    assert!(!full.contains("handoffs") && !full.contains("agent_tree y mission_status"), "{full}");
    assert!(full.contains("· term t-term9"), "linked terminal ref missing:\n{full}");
    assert!(full.contains("edited: aether/world.rs, aether/quota.rs"), "edited files missing:\n{full}");
    assert!(full.contains("## Working roots") && full.contains("## Programs you can start") && full.contains("## Observation limits"));

    let delta = world_with_events_and_rows_tuned(&w, &[], None, &Ambient::Overview, &hints, true);
    assert!(delta.contains("## What you may do alone"), "autonomy switches remain on delta turns");
    assert!(!delta.contains("## Working roots"), "static working roots omitted on delta turns:\n{delta}");
    assert!(!delta.contains("## Programs you can start"), "static programs omitted on delta turns:\n{delta}");
    assert!(!delta.contains("## Observation limits"), "static observation limits omitted on delta turns:\n{delta}");
    assert!(delta.len() < full.len(), "delta world must be smaller than full world");

    let mut tailed = delta.clone();
    let view = crate::aether::visible_context::ChatView {
        error: Some("E-999".into()),
        ..Default::default()
    };
    append_volatile_tail(&mut tailed, Some("<ui_hint>v</ui_hint>\n"), Some(&view), Some("<purpose_index>p</purpose_index>\n"));
    assert!(tailed.starts_with(&delta), "append_volatile_tail must preserve static prefix at byte 0");
    let tail = &tailed[delta.len()..];
    assert!(tail.contains("<purpose_index>p</purpose_index>") && tail.contains("E-999") && tail.contains("<ui_hint>v</ui_hint>"), "{tail}");
}
