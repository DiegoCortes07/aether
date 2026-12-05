//! The states `session_rows` gives a turn that ends asking the user or interrupted (odd/tasks/subagents-and-attention-states.md
//! S2, S3), and the child rows `session_rows_with_actors` gives a sub-agent inside its parent's session (S1).
use super::*;
use crate::model::{Agent, AgentEvent, Kind, TURN_ABORTED};

fn ev(agent: Agent, session: &str, ts: u64, kind: Kind) -> AgentEvent {
    AgentEvent::new(agent, session, ts, kind)
}
fn claude(ts: u64, kind: Kind) -> AgentEvent {
    ev(Agent::Claude, "s", ts, kind)
}
fn message(mut e: AgentEvent, asks: bool) -> AgentEvent {
    e.asks = asks;
    e
}
fn tool(mut e: AgentEvent, name: &str, call: &str) -> AgentEvent {
    e.tool = Some(name.into());
    e.call_id = Some(call.into());
    e
}
fn actor(mut e: AgentEvent, id: &str) -> AgentEvent {
    e.actor_id = Some(id.into());
    e.actor = Some("Explore".into());
    e
}
fn state(events: &[AgentEvent], id: &str) -> &'static str {
    session_rows(events).into_iter().find(|r| r.id == id).unwrap().state
}

#[test]
fn a_turn_whose_last_answer_asks_the_user_waits_for_the_answer_and_a_plain_one_rests() {
    let asks = [claude(1, Kind::Prompt), message(claude(2, Kind::Message), true), claude(3, Kind::TurnEnd)];
    assert_eq!(state(&asks, "s"), "waiting-answer");
    // The hook's own copy of the answer says it as well.
    let hook = [claude(1, Kind::Prompt), message(claude(3, Kind::TurnEnd), true)];
    assert_eq!(state(&hook, "s"), "waiting-answer");
    // A question in the middle of the turn, followed by work and a plain answer, is not the end.
    let done = [
        claude(1, Kind::Prompt),
        message(claude(2, Kind::Message), true),
        tool(claude(3, Kind::ToolStart), "Bash", "c1"),
        tool(claude(4, Kind::ToolEnd), "Bash", "c1"),
        message(claude(5, Kind::Message), false),
        claude(6, Kind::TurnEnd),
    ];
    assert_eq!(state(&done, "s"), "idle");
    // A question then a tool and no other answer: the tool was the last word.
    let worked = [claude(1, Kind::Prompt), message(claude(2, Kind::Message), true), tool(claude(3, Kind::ToolStart), "Bash", "c1"), claude(4, Kind::TurnEnd)];
    assert_eq!(state(&worked, "s"), "idle");
    // The next prompt is a new turn.
    let next = [asks.to_vec(), vec![claude(4, Kind::Prompt)]].concat();
    assert_eq!(state(&next, "s"), "working");
}

#[test]
fn an_open_question_tool_waits_for_the_answer_and_the_answer_goes_on_with_the_turn() {
    for name in ["AskUserQuestion", "ExitPlanMode", "request_user_input"] {
        let open = [claude(1, Kind::Prompt), tool(claude(2, Kind::ToolStart), name, "q")];
        assert_eq!(state(&open, "s"), "waiting-answer", "{name}");
        let answered = [open.to_vec(), vec![tool(claude(3, Kind::ToolEnd), name, "q"), claude(4, Kind::ModelCall)]].concat();
        assert_eq!(state(&answered, "s"), "working", "{name}");
    }
    // Another tool alongside keeps the question visible.
    let both = [tool(claude(1, Kind::ToolStart), "Bash", "b"), tool(claude(2, Kind::ToolStart), "AskUserQuestion", "q")];
    assert_eq!(state(&both, "s"), "waiting-answer");
    assert_eq!(state(&[tool(claude(1, Kind::ToolStart), "Bash", "b")], "s"), "running-tool");
}

#[test]
fn an_interrupted_turn_is_interrupted_not_at_rest() {
    let mut end = claude(3, Kind::TurnEnd);
    end.detail = Some(TURN_ABORTED.into());
    let events = [claude(1, Kind::Prompt), message(claude(2, Kind::Message), true), end];
    assert_eq!(state(&events, "s"), "interrupted");
}

#[test]
fn late_lines_of_an_ended_turn_do_not_reopen_it() {
    let ended = vec![claude(1, Kind::Prompt), tool(claude(2, Kind::ToolStart), "Bash", "c1"), claude(3, Kind::TurnEnd)];
    for late in [message(claude(4, Kind::Message), false), tool(claude(4, Kind::ToolEnd), "Bash", "c1"), claude(4, Kind::SubagentEnd), claude(4, Kind::Reasoning)] {
        let kind = late.kind;
        assert_eq!(state(&[ended.clone(), vec![late]].concat(), "s"), "idle", "{kind:?}");
    }
    // A late copy of the answer that asks makes the rest a question.
    assert_eq!(state(&[ended.clone(), vec![message(claude(4, Kind::Message), true)]].concat(), "s"), "waiting-answer");
    // New work does reopen it: a model call (a wake-up turn), a tool, a permission, an error.
    assert_eq!(state(&[ended.clone(), vec![claude(4, Kind::ModelCall)]].concat(), "s"), "working");
    assert_eq!(state(&[ended.clone(), vec![tool(claude(4, Kind::ToolStart), "Bash", "c2")]].concat(), "s"), "running-tool");
    assert_eq!(state(&[ended.clone(), vec![claude(4, Kind::PermissionRequest)]].concat(), "s"), "waiting-permission");
    assert_eq!(state(&[ended, vec![claude(4, Kind::Error)]].concat(), "s"), "error");
}

#[test]
fn a_sub_agent_question_is_for_its_parent_not_the_user() {
    let mut end = ev(Agent::Codex, "child", 3, Kind::TurnEnd);
    end.parent_session_id = Some("root".into());
    end.asks = true;
    let events = [ev(Agent::Codex, "root", 1, Kind::Prompt), end];
    assert_eq!(state(&events, "child"), "idle");
}

#[test]
fn a_claude_sub_agent_moves_only_its_parents_clock_and_permission_waits() {
    let mut sub_model = actor(claude(3, Kind::ModelCall), "a1");
    sub_model.model = Some("claude-haiku".into());
    let mut own_model = claude(1, Kind::Prompt);
    own_model.model = Some("claude-opus".into());
    let events = [
        own_model,
        claude(2, Kind::TurnEnd),
        // A background sub-agent keeps working after its parent's turn ended.
        sub_model,
        actor(tool(claude(4, Kind::ToolStart), "Bash", "c1"), "a1"),
    ];
    let row = session_rows(&events).into_iter().find(|r| r.id == "s").unwrap();
    assert_eq!((row.state, row.model.as_deref(), row.last_ts, row.open_tools.len()), ("idle", Some("claude-opus"), 4, 0));
    // A permission the sub-agent asks for still stops the session.
    let waits = [events.to_vec(), vec![actor(claude(5, Kind::PermissionRequest), "a1")]].concat();
    assert_eq!(state(&waits, "s"), "waiting-permission");
    // A Gentle Shell child names its parent: its own events still make its own state.
    let mut pi = actor(ev(Agent::Claude, "pi-child", 1, Kind::ToolStart), "task");
    pi.parent_session_id = Some("pi-root".into());
    assert_eq!(state(&[pi], "pi-child"), "running-tool");
}

#[test]
fn a_claude_sub_agent_inside_its_parents_session_is_a_child_row_of_its_own() {
    let mut start = claude(2, Kind::SubagentStart);
    start.call_id = Some("agent-a1".into());
    start.tool = Some("Explore".into());
    let events = vec![
        claude(1, Kind::Prompt),
        tool(claude(2, Kind::ToolStart), "Agent", "t1"),
        start,
        actor(claude(3, Kind::ModelCall), "a1"),
        actor(tool(claude(4, Kind::ToolStart), "Read", "r1"), "a1"),
    ];
    let rows = session_rows_with_actors(&events);
    let id = actor_row_id("s", "a1");
    assert_eq!(id, "s/agent-a1");
    assert_eq!(actor_of_row_id(&id), Some(("s", "a1")));
    assert_eq!(actor_of_row_id("plain-session"), None);
    let child = rows.iter().find(|r| r.id == id).expect("the sub-agent has its own row");
    assert_eq!((child.parent.as_deref(), child.agent.as_str(), child.state, child.open_tools.len()), (Some("s"), "claude", "running-tool", 1));
    let parent = rows.iter().find(|r| r.id == "s").unwrap();
    assert_eq!((parent.state, parent.open_tools.len()), ("running-tool", 1), "the parent's own Agent call is what is open in it");
    assert_eq!(rows.len(), 2);
    // Its end mark on the parent's side rests it; a sub-agent's question is not one for the user.
    let mut end = claude(5, Kind::SubagentEnd);
    end.call_id = Some("a1".into());
    let rested = [events.clone(), vec![message(actor(claude(5, Kind::Message), "a1"), true), end]].concat();
    assert_eq!(session_rows_with_actors(&rested).iter().find(|r| r.id == id).unwrap().state, "idle");
    // It ends with its parent.
    let gone = [events.clone(), vec![claude(6, Kind::SessionEnd)]].concat();
    let child = session_rows_with_actors(&gone).into_iter().find(|r| r.id == id).unwrap();
    assert!(child.ended && child.state == "ended");
    // Without sub-agents nothing is added, and AETHER's own rows never carry them.
    assert_eq!(session_rows_with_actors(&events[..2]).len(), 1);
    assert_eq!(session_rows(&events).len(), 1);
}
