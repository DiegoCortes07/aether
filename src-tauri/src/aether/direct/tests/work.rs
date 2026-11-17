//! The work-control commands of S13 through `run_direct`: one allowlisted key behind the user's yes (approve, deny,
//! interrupt), a restart that stops then starts again, and the read-only views (alerts, worktrees, memory, profiles).
//! The same rig as the S11 commands: a model that counts its calls and a fake host that logs every byte it receives.
use super::*;
use crate::assistant::actions::RawProposal;
use crate::engram::{self, MemoryClient};
use crate::terminal::gentle_profiles::ProfileInfo;

/// The question Claude Code shows before running a command, as the host's tail returns it.
fn prompt_screen() -> Vec<String> {
    ["Bash command", "  cargo test", "  Runs the tests", "", "Do you want to proceed?", "❯ 1. Yes", "  2. Yes, and don't ask again", "  3. No"]
        .map(str::to_owned).to_vec()
}

/// `a1` belongs to the session `s-a1`, whose last event is a permission request: it waits at its own prompt.
fn waiting(r: &Rig) {
    r.host.sessions.lock().unwrap()[0].linked_session_id = Some("s-a1".into());
    r.store.push(AgentEvent::new(Agent::Codex, "s-a1", crate::collector::now_ms(), Kind::PermissionRequest));
    *r.host.tail.lock().unwrap() = prompt_screen();
}

fn key(r: &Rig, target: &str, intent: &str) -> Direct {
    r.direct("agent_key", serde_json::json!({ "target": target, "key": intent }))
}

/// The `what` of the last confirmation card.
fn card(r: &Rig) -> String {
    r.events.lock().unwrap().iter().rev().find_map(|e| if let AetherEvent::Confirm { what, .. } = e { Some(what.clone()) } else { None }).expect("a card")
}

fn answer(direct: Direct) -> serde_json::Value {
    let Direct::Answer(text) = direct else { panic!("an answer: {direct:?}") };
    serde_json::from_str(&text).unwrap()
}

#[test]
fn approve_shows_the_question_and_presses_enter_only_after_the_yes_audited_and_without_the_model() {
    let r = rig();
    waiting(&r);
    let Direct::Asked(question) = key(&r, "cod", "approve") else { panic!("asks") };
    assert!(question.starts_with("Para esto necesito tu OK: voy a pulsar Enter en ") && question.contains("aprobar el permiso"), "{question}");
    assert!(!question.contains("Do you want"), "the spoken question stays one sentence: {question}");
    let what = card(&r);
    assert!(what.contains("Su pantalla ahora") && what.contains("│ Do you want to proceed?") && what.contains("│ ❯ 1. Yes") && what.contains("│ cargo test"), "the card shows what is answered: {what}");
    assert!(!what.contains("│ Bash command"), "only the last lines: {what}");
    assert!(r.writes().is_empty() && r.audit("term_key").is_empty(), "nothing is pressed or audited before the yes");
    let reply = r.aether.say("sí").unwrap().reply;
    assert_eq!(reply, "Hecho. Tecla enviada.");
    assert_eq!(r.writes(), ["a1:\r"], "exactly one Enter, to that terminal");
    assert_eq!(r.audit("term_key"), [(true, "ok".to_owned())]);
    let row = r.memory.audit_list(10).into_iter().find(|a| a.action_kind == "term_key").unwrap();
    assert_eq!(row.payload, "approve");
    assert!(row.target_session.as_deref().is_some_and(|t| t.starts_with("t-a1 | ") && t.contains("owner=s-a1")), "{:?}", row.target_session);
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn deny_presses_esc_a_no_presses_nothing_and_interrupt_needs_no_question() {
    let r = rig();
    waiting(&r);
    let Direct::Asked(question) = key(&r, "t-a1", "deny") else { panic!("asks") };
    assert!(question.contains("pulsar Esc en ") && question.contains("rechazar el permiso"), "{question}");
    assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
    assert!(r.writes().is_empty());
    assert_eq!(r.audit("term_key"), [(false, "rejected".to_owned())]);
    assert!(matches!(key(&r, "t-a1", "deny"), Direct::Asked(_)));
    assert_eq!(r.aether.say("sí").unwrap().reply, "Hecho. Tecla enviada.");
    assert_eq!(r.writes(), ["a1:\x1b"]);
    // A working agent (no question) can be interrupted: Esc too, still only after the yes.
    r.host.sessions.lock().unwrap()[1].linked_session_id = Some("s-a2".into());
    r.host.log.lock().unwrap().clear();
    let Direct::Asked(question) = key(&r, "rev", "interrupt") else { panic!("asks") };
    assert!(question.contains("interrumpir lo que está haciendo"), "{question}");
    assert!(card(&r).contains("Su pantalla ahora"), "the card shows its screen too");
    assert!(r.writes().is_empty());
    assert_eq!(r.aether.say("sí").unwrap().reply, "Hecho. Tecla enviada.");
    assert_eq!(r.writes(), ["a2:\x1b"]);
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn an_answer_is_refused_unless_the_agent_waits_and_only_the_allowlisted_keys_exist() {
    let r = rig();
    // Linked but with no permission request in its events: working, idle or unknown is not waiting.
    r.host.sessions.lock().unwrap()[0].linked_session_id = Some("s-a1".into());
    r.store.push(AgentEvent::new(Agent::Codex, "s-a1", crate::collector::now_ms(), Kind::Prompt));
    let Direct::Refused(why) = key(&r, "t-a1", "approve") else { panic!("refused") };
    assert!(why.contains("no ve que ese agente esté esperando un permiso"), "{why}");
    // A native launch never shows its prompts to Radar: its state is unknown, so it is refused too.
    assert!(matches!(key(&r, "t-a3", "deny"), Direct::Refused(why) if why.contains("esperando un permiso")));
    assert!(matches!(key(&r, "t-a1", "ctrl-c"), Direct::Refused(why) if why.contains("solo approve, deny o interrupt")));
    assert!(r.writes().is_empty() && r.confirms() == 0 && r.audit("term_key").is_empty());
    // Typed commands only: the model's tool table does not know it, and a model's proposal cannot carry it.
    let model = r.aether.run_tool(&Call { tool: "agent_key".into(), args: serde_json::json!({ "target": "t-a1", "key": "approve" }) }, 4_000);
    assert!(matches!(&model, ToolOutcome::Result(text) if text.starts_with("refused: unknown tool")), "the model cannot press keys");
    waiting(&r);
    let raw = RawProposal { title: "x".into(), target_session: "t-a1".into(), action: "term_key".into(), payload: "approve".into(), explanation: String::new(), launch: LaunchOptions::default() };
    let (issued, refused, auto) = r.aether.assistant.propose(&raw, None);
    assert!(issued.is_none() && auto.is_none(), "a model's proposal gets no token");
    assert!(refused.is_some_and(|why| why.contains("comando que escribiste")));
    assert!(r.writes().is_empty() && r.model_calls() == 0);
}

#[test]
fn an_answer_whose_question_changed_after_the_card_presses_nothing() {
    let r = rig();
    waiting(&r);
    assert!(matches!(key(&r, "t-a1", "approve"), Direct::Asked(_)));
    // The agent asked something else in the meantime (or the question was answered elsewhere).
    *r.host.tail.lock().unwrap() = vec!["Do you want to delete the folder?".into(), "❯ 1. Yes".into(), "  2. No".into()];
    let reply = r.aether.say("sí").unwrap().reply;
    assert_eq!(reply, "No pude hacerlo: La pregunta del agente cambió desde que te la mostré; no se envió nada");
    assert!(r.writes().is_empty(), "no Enter for a question the user did not see");
    assert_eq!(r.audit("term_key"), [(true, "failed".to_owned())]);
}

#[test]
fn an_answer_whose_agent_stopped_waiting_after_the_card_presses_nothing() {
    for intent in ["approve", "deny"] {
        let r = rig();
        waiting(&r);
        assert!(matches!(key(&r, "t-a1", intent), Direct::Asked(_)), "{intent}");
        // The permission was answered elsewhere: the session moved on, while its last lines still read the same.
        r.store.push(AgentEvent::new(Agent::Codex, "s-a1", crate::collector::now_ms() + 1_000, Kind::ToolStart));
        let reply = r.aether.say("sí").unwrap().reply;
        assert_eq!(reply, "No pude hacerlo: Radar ya no ve que ese agente esté esperando un permiso; no se envió nada", "{intent}");
        assert!(r.writes().is_empty(), "{intent}: no key for a question that is gone");
        assert_eq!(r.audit("term_key"), [(true, "failed".to_owned())], "{intent}");
    }
}

#[test]
fn restart_stops_a_running_agent_then_starts_it_again_resuming_its_session_after_the_yes() {
    let r = rig();
    r.host.sessions.lock().unwrap()[1].linked_session_id = Some("0123456789abcdef".into());
    let Direct::Asked(question) = r.direct("restart_agent", serde_json::json!({ "target": "rev" })) else { panic!("asks") };
    assert!(question.contains("detener t-a2 y todo lo que inició, y volver a iniciar Claude Code en "), "{question}");
    assert!(question.contains("reanudando su sesión 0123456789abcdef"), "{question}");
    assert!(r.writes().is_empty() && r.audit("term_restart").is_empty(), "nothing is stopped or started before the yes");
    assert_eq!(r.aether.say("sí").unwrap().reply, "Hecho. Agente reiniciado.");
    assert_eq!(r.writes(), ["kill a2".to_owned(), format!("resume claude {} 0123456789abcdef None", r.repo())]);
    assert_eq!(r.audit("term_restart"), [(true, "ok".to_owned())]);
    let row = r.memory.audit_list(10).into_iter().find(|a| a.action_kind == "term_restart").unwrap();
    assert!(row.target_session.as_deref().is_some_and(|t| t.contains("resume=0123456789abcdef")), "{:?}", row.target_session);
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn restart_of_an_ended_terminal_with_no_session_starts_fresh_and_a_no_runs_nothing() {
    let r = rig();
    // A default profile is Gentle Shell's: for Claude Code it is not a choice and is not refused either.
    let args = serde_json::json!({ "target": "t-a4", "profile": "work" });
    let Direct::Asked(question) = r.direct("restart_agent", args.clone()) else { panic!("asks") };
    assert!(question.contains("(t-a4 ya terminó) volver a iniciar Claude Code") && question.contains("con una sesión nueva"), "{question}");
    assert!(!question.contains("perfil"), "{question}");
    assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
    assert!(r.writes().is_empty());
    assert_eq!(r.audit("term_restart"), [(false, "rejected".to_owned())]);
    assert!(matches!(r.direct("restart_agent", args), Direct::Asked(_)));
    assert_eq!(r.aether.say("sí").unwrap().reply, "Hecho. Agente reiniciado.");
    assert_eq!(r.writes(), [format!("spawn claude {}", r.repo())], "nothing to stop; a plain start");
    // Typed commands only, like the keys.
    let model = r.aether.run_tool(&Call { tool: "restart_agent".into(), args: serde_json::json!({ "target": "t-a4" }) }, 4_000);
    assert!(matches!(&model, ToolOutcome::Result(text) if text.starts_with("refused: unknown tool")));
    let raw = RawProposal { title: "x".into(), target_session: "t-a4".into(), action: "term_restart".into(), payload: String::new(), explanation: String::new(), launch: LaunchOptions::default() };
    assert!(r.aether.assistant.propose(&raw, None).1.is_some_and(|why| why.contains("comando que escribiste")));
}

#[test]
fn alerts_list_the_sessions_waiting_or_in_error_newest_first_with_their_terminal() {
    let r = rig();
    let now = crate::collector::now_ms();
    r.host.sessions.lock().unwrap()[0].linked_session_id = Some("s-a1".into());
    r.store.push(AgentEvent::new(Agent::Codex, "s-a1", now - 5_000, Kind::PermissionRequest));
    r.store.push(AgentEvent::new(Agent::Claude, "s-err", now - 1_000, Kind::Error));
    r.store.push(AgentEvent::new(Agent::Claude, "s-busy", now - 500, Kind::Prompt));
    r.store.push(AgentEvent::new(Agent::Claude, "s-old", now - crate::assistant::LIVE_WINDOW_MS - 60_000, Kind::Error));
    let value = answer(r.direct("work_alerts", serde_json::json!({})));
    let rows = value["rows"].as_array().unwrap();
    let seen: Vec<(&str, &str, Option<&str>)> = rows.iter().map(|row| (row["session"].as_str().unwrap(), row["state"].as_str().unwrap(), row["target"].as_str())).collect();
    assert_eq!(seen, [("s-err", "error", None), ("s-a1", "waiting-permission", Some("t-a1"))]);
    assert!(r.writes().is_empty() && r.confirms() == 0 && r.model_calls() == 0);
}

#[test]
fn a_cut_list_of_alerts_says_it_was_cut() {
    let r = rig();
    let now = crate::collector::now_ms();
    for i in 0..21 {
        r.store.push(AgentEvent::new(Agent::Claude, format!("s-{i:02}"), now - 1_000 + i, Kind::Error));
    }
    let value = answer(r.direct("work_alerts", serde_json::json!({})));
    assert_eq!(value["rows"].as_array().map(Vec::len), Some(20));
    assert_eq!(value["truncated"], true, "a cut list never reads as complete");
    assert_eq!(value["rows"][0]["session"], "s-20", "newest first");
}

#[test]
fn worktrees_list_the_missions_and_the_repositorys_own_worktrees_through_the_guards() {
    let r = rig();
    let value = answer(r.direct("work_worktrees", serde_json::json!({ "repo": r.repo() })));
    assert_eq!(value["missions"], serde_json::json!([]));
    let trees = value["worktrees"].as_array().expect("the repository's worktrees");
    assert_eq!(trees.len(), 1, "{value}");
    assert!(trees[0]["path"].as_str().is_some_and(|p| p.ends_with("proj")), "{value}");
    assert!(trees[0]["branch"].is_string() && trees[0]["head"].as_str().is_some_and(|h| h.len() == 7), "{value}");
    // A folder outside the working roots and the seen projects is never read.
    let outside = std::env::temp_dir().to_string_lossy().into_owned();
    let value = answer(r.direct("work_worktrees", serde_json::json!({ "repo": outside })));
    assert!(value["repoNote"].as_str().is_some_and(|n| n.contains("no la leí")) && value.get("worktrees").is_none(), "{value}");
    // A mission's worktree is listed with its terminal.
    assert!(matches!(r.direct("dispatch_mission", serde_json::json!({ "repo": r.repo(), "task": "agrega un test", "slug": "wt" })), Direct::Asked(_)));
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    let value = answer(r.direct("work_worktrees", serde_json::json!({ "repo": r.repo() })));
    let mission = &value["missions"][0];
    assert_eq!((mission["slug"].as_str(), mission["alive"].as_bool()), (Some("wt"), Some(true)), "{value}");
    assert!(mission["branch"].as_str().is_some_and(|b| b.starts_with("aether/wt-")), "{value}");
    assert_eq!(value["worktrees"].as_array().map(Vec::len), Some(2), "git now lists the mission's worktree too: {value}");
    assert_eq!(r.model_calls(), 0);
}

/// An Engram that knows one project, `proj`, at one folder, and counts the reads it is asked for.
struct Recall { folder: String, reads: Mutex<Vec<String>> }
impl MemoryClient for Recall {
    fn projects(&self) -> Result<engram::Projects, engram::Failure> {
        Ok(engram::Projects { items: vec![engram::ProjectIdentity { key: "proj".into(), directories: vec![self.folder.clone()] }], partial: false, truncated: false })
    }
    fn search(&self, project: &str, query: &str, _: usize) -> Result<engram::Page, engram::Failure> {
        self.reads.lock().unwrap().push(format!("search {project} {query}"));
        let o = engram::Observation { id: 7, title: "decisión del login".into(), kind: "decision".into(), project: project.into(), topic_key: String::new(), content: "usar tokens cortos".into(), created_at: "2026-11-01".into() };
        Ok(engram::Page { items: vec![o], omitted: 0, malformed: 0 })
    }
    fn context(&self, project: &str) -> Result<engram::Context, engram::Failure> {
        self.reads.lock().unwrap().push(format!("context {project}"));
        Ok(engram::Context { text: "el login usa tokens".into(), omitted: 0, echoed: false })
    }
}

#[test]
fn memory_reads_only_the_project_engram_maps_to_that_exact_folder() {
    let r = rig();
    let unplugged = answer(r.direct("work_memory", serde_json::json!({ "folder": r.repo() })));
    assert!(unplugged["status"].as_str().is_some_and(|s| s.starts_with("Engram")), "{unplugged}");
    assert_eq!(unplugged["note"], "Engram no está conectado en este proceso.", "no client is one sentence, never a crash");
    let recall = Arc::new(Recall { folder: r.repo(), reads: Mutex::new(vec![]) });
    r.aether.set_memory_client(recall.clone());
    let context = answer(r.direct("work_memory", serde_json::json!({ "folder": r.repo() })));
    assert_eq!(context["project"], "proj");
    assert_eq!(context["memory"]["context"], "el login usa tokens", "{context}");
    let found = answer(r.direct("work_memory", serde_json::json!({ "folder": r.repo(), "query": "login" })));
    assert_eq!(found["memory"]["rows"][0]["title"], "decisión del login", "{found}");
    assert_eq!(*recall.reads.lock().unwrap(), ["context proj", "search proj login"]);
    // Another folder with the same name is only a candidate: nothing is read for it.
    let other = format!("{}-copy/proj", r.t.root.to_string_lossy());
    let guess = answer(r.direct("work_memory", serde_json::json!({ "folder": other })));
    assert!(guess.get("memory").is_none() && guess["candidates"] == serde_json::json!(["proj"]), "{guess}");
    assert_eq!(recall.reads.lock().unwrap().len(), 2, "a candidate is never read");
    let none = answer(r.direct("work_memory", serde_json::json!({})));
    assert!(none["note"].as_str().is_some_and(|n| n.contains("selecciona en el radar")), "{none}");
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn profiles_are_listed_and_an_unknown_one_is_refused_naming_the_saved_ones() {
    let r = rig();
    r.aether.set_profile_source(Arc::new(|| vec![
        ProfileInfo { name: "cheap".into(), orchestrator_model: Some("opencode/beam-free".into()), orchestrator_thinking: None, worker_model: None, active: false },
        ProfileInfo { name: "work".into(), orchestrator_model: Some("claude-bridge/claude-opus-5-5".into()), orchestrator_thinking: Some("medium".into()), worker_model: None, active: true },
    ]));
    let all = answer(r.direct("gentle_profiles", serde_json::json!({})));
    let names: Vec<&str> = all["profiles"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["cheap", "work"]);
    assert_eq!(all["profiles"][1]["active"], true);
    assert_eq!(answer(r.direct("gentle_profiles", serde_json::json!({ "name": "work" })))["chosen"], "work");
    let Direct::Refused(why) = r.direct("gentle_profiles", serde_json::json!({ "name": "nope" })) else { panic!("refused") };
    assert!(why.contains("«nope» no existe") && why.contains("guardados: cheap, work"), "{why}");
}

#[test]
fn a_cancel_before_a_command_does_not_stop_it_and_the_project_card_keeps_its_guards() {
    let r = rig();
    assert_eq!(r.aether.cancel_turn(), "idle");
    let value = answer(r.direct("project_card", serde_json::json!({ "path": r.repo() })));
    assert_eq!(value["state"], "available", "a cancelled turn before does not make the command partial: {value}");
    assert!(value["card"].as_str().is_some_and(|c| !c.is_empty()), "{value}");
    let outside = std::env::temp_dir().to_string_lossy().into_owned();
    let refused = answer(r.direct("project_card", serde_json::json!({ "path": outside })));
    assert_eq!(refused["state"], "refused", "{refused}");
}

#[test]
fn the_state_of_a_watched_session_is_what_its_events_last_said() {
    let r = rig();
    let now = crate::collector::now_ms();
    r.store.push(AgentEvent::new(Agent::Claude, "s-1", now - 3, Kind::Prompt));
    r.store.push(AgentEvent::new(Agent::Claude, "s-1", now - 2, Kind::PermissionRequest));
    r.store.push(AgentEvent::new(Agent::Claude, "s-2", now - 1, Kind::TurnEnd));
    let ids = ["s-1".to_owned(), "s-2".to_owned(), "s-none".to_owned()];
    assert_eq!(r.aether.session_states(&ids), [Some("waiting-permission"), Some("idle"), None]);
    assert!(r.aether.session_states(&[]).is_empty());
}

#[test]
fn forget_asks_even_with_every_switch_on_then_forgets_the_ended_terminal_once_audited() {
    let r = rig();
    r.autonomy(true);
    let Direct::Asked(question) = r.direct("forget_terminal", serde_json::json!({ "target": "old" })) else { panic!("asks") };
    let base = r.t.repo.file_name().unwrap().to_string_lossy().into_owned();
    assert!(question.starts_with(&format!("Para esto necesito tu OK: voy a olvidar t-a4 (claude · {base}), que ya terminó")), "{question}");
    assert_eq!(r.confirms(), 1, "the card went out");
    assert!(r.writes().is_empty() && r.audit("term_forget").is_empty(), "nothing is forgotten or recorded before the yes");
    assert_eq!(r.aether.say("sí").unwrap().reply, "Hecho. Terminal olvidada.");
    assert_eq!(r.writes(), ["forget a4"]);
    assert_eq!(r.audit("term_forget"), [(true, "ok".to_owned())]);
    assert!(!r.host.sessions.lock().unwrap().iter().any(|s| s.id == "a4"), "the host no longer lists it");
    // «no» cancels, and the rejection is audited.
    r.host.sessions.lock().unwrap().push(agent("a5", "codex", "viejo", &r.repo(), false));
    assert!(matches!(r.direct("forget_terminal", serde_json::json!({ "target": "t-a5" })), Direct::Asked(_)));
    assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
    assert_eq!(r.writes(), ["forget a4"]);
    assert_eq!(r.audit("term_forget").len(), 2);
    assert_eq!(r.model_calls(), 0);
}

#[test]
fn forget_refuses_an_alive_terminal_and_the_model_can_never_reach_it() {
    let r = rig();
    assert_eq!(r.direct("forget_terminal", serde_json::json!({ "target": "t-a1" })), Direct::Refused("La terminal t-a1 está viva; ciérrala con x o /stop".into()));
    assert_eq!(r.confirms(), 0, "nothing is asked");
    // A prefix names the ended terminal too: an alive one is not preferred over it.
    assert!(matches!(r.direct("forget_terminal", serde_json::json!({ "target": "old" })), Direct::Asked(_)));
    // The model's tool table does not know it, and a proposal of the action is refused whatever the switches say.
    r.autonomy(true);
    let model = r.aether.run_tool(&Call { tool: "forget_terminal".into(), args: serde_json::json!({ "target": "t-a4" }) }, 4_000);
    assert!(matches!(&model, ToolOutcome::Result(text) if text.starts_with("refused: unknown tool")));
    let raw = RawProposal { title: "x".into(), target_session: "t-a4".into(), action: "term_forget".into(), payload: String::new(), explanation: String::new(), launch: LaunchOptions::default() };
    assert!(r.aether.assistant.propose(&raw, None).1.is_some_and(|why| why.contains("comando que escribiste")));
    assert!(r.writes().is_empty() && r.audit("term_forget").is_empty());
    assert_eq!(r.model_calls(), 0);
}
