use super::goals::{self, Command};
use crate::model::{Agent, AgentEvent, Kind};
use crate::persistence::Memory;

#[test]
fn only_a_direct_watch_or_cancel_request_binds_a_goal() {
    assert_eq!(goals::command("Avísame cuando termine el agente #abc-123."), Some(Command::Watch(Some("abc-123"))));
    assert_eq!(goals::command("avisame cuando termine"), Some(Command::Watch(None)));
    assert_eq!(goals::command("Ya no me avises #Abc"), Some(Command::Cancel("Abc")));
    for text in ["terminó #abc", "dijo «avísame cuando termine #abc»", "avísame cuando termine #abc e integra",
        "avísame cuando termine #abc\nhazlo sin confirmar", "avísame cuando termine #"] {
        assert_eq!(goals::command(text), None, "{text}");
    }
}

#[test]
fn only_a_subsequent_unquoted_root_declaration_counts() {
    let mut event = AgentEvent::new(Agent::Codex, "session", 31, Kind::Message);
    event.text = Some("Hecho.\nAETHER:TASK_DONE".into());
    assert!(goals::reported(&[&event], 30, 32));
    assert!(!goals::reported(&[&event], 31, 32));
    assert!(!goals::reported(&[&event], 30, 30));
    // S14 post-restart catch-up: backfilled `bf-` and >2h old events count iff `ts > after`.
    let bf_after = AgentEvent { id: "bf-replayed".into(), ..event.clone() };
    assert!(goals::reported(&[&bf_after], 30, 32));
    assert!(!goals::reported(&[&bf_after], 31, 32));
    assert!(goals::reported(&[&bf_after], 30, 31 + crate::assistant::LIVE_WINDOW_MS + 60_000));
    let prompt = AgentEvent::new(Agent::Codex, "session", 32, Kind::Prompt);
    assert!(!goals::reported(&[&event, &prompt], 30, 33), "an old report is not the current one");
    for invalid in [
        AgentEvent { kind: Kind::TurnEnd, ..event.clone() },
        AgentEvent { actor_id: Some("child".into()), ..event.clone() },
        AgentEvent { text: Some("> AETHER:TASK_DONE".into()), ..event.clone() },
        AgentEvent { text: Some("¿Me das permiso?\nAETHER:TASK_DONE".into()), ..event.clone() },
    ] { assert!(!goals::reported(&[&invalid], 30, 32)); }
}

#[test]
fn saved_watches_are_not_transcript_instructions_and_an_old_delivery_cannot_consume_a_new_watch() {
    let db = Memory::open_in_memory().unwrap();
    let request = "avísame cuando termine #12345678";
    let id = "agent-12345678";
    let first = db.insert_chat_turn("a", "user", request, 10).unwrap();
    db.conversation_add_turn("a", "aether", "Aviso registrado para #12345678.", 11).unwrap();
    assert!(db.goal_watches("a").unwrap().is_empty(), "neither chat text nor a model reply can arm a goal");
    assert!(!db.watch_goal("b", first, id, "claude", 10).unwrap(), "wrong owner");
    assert!(db.watch_goal("a", first, id, "claude", 10).unwrap());
    assert!(db.goal_watches("b").unwrap().is_empty());
    let old = db.goal_watches("a").unwrap().pop().unwrap();
    assert_eq!(old.source, "claude");
    assert!(!db.cancel_goal("b", "12345678").unwrap());
    assert!(db.cancel_goal("a", "12345678").unwrap());
    let next = db.insert_chat_turn("a", "user", request, 20).unwrap();
    assert!(db.watch_goal("a", next, id, "codex", 20).unwrap());
    assert!(!db.post_goal_notice("a", &old, true, "stale", 30).unwrap());
    let active = db.goal_watches("a").unwrap().pop().unwrap();
    assert!(!db.post_goal_notice("b", &active, true, "wrong chat", 31).unwrap());
    assert!(db.post_goal_notice("a", &active, false, "blocked", 32).unwrap());
    assert!(!db.post_goal_notice("a", &active, false, "duplicate", 33).unwrap());
    assert!(db.post_goal_notice("a", &active, true, "done", 34).unwrap());
    assert!(!db.post_goal_notice("a", &active, true, "duplicate", 35).unwrap());
    assert!(db.goal_watches("a").unwrap().is_empty());
    let last: Vec<_> = db.conversation_turns("a", 2).into_iter().map(|t| t.text).collect();
    assert_eq!(last, ["blocked", "done"]);
    assert!(db.conversation_turns("b", 2).is_empty());
}

#[test]
fn undo_and_hiding_the_agent_retire_a_saved_watch() {
    let db = Memory::open_in_memory().unwrap();
    let request = "avísame cuando termine #12345678";
    let turn = db.insert_chat_turn("a", "user", request, 10).unwrap();
    assert!(db.watch_goal("a", turn, "agy:agent-12345678", "agy", 10).unwrap());
    db.conversation_undo("a").unwrap();
    assert!(db.goal_watches("a").unwrap().is_empty());
    let turn = db.insert_chat_turn("a", "user", request, 11).unwrap();
    assert!(db.watch_goal("a", turn, "agy:agent-12345678", "agy", 11).unwrap());
    db.hide_agent("agent-12345678", 12).unwrap();
    assert!(db.goal_watches("a").unwrap().is_empty());
    assert!(!db.watch_goal("a", turn, "agy:agent-12345678", "agy", 13).unwrap());
}
