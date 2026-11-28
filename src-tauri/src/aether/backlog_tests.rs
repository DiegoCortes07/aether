//! The backlog of a reply on its own: what it keeps, in which order, and what it tells the model. How it runs after an
//! answer is tested through `Aether::say` (`dispatch/tools_tests.rs`).
use super::backlog::{Backlog, MAX_QUEUED};
use super::protocol::Call;
use serde_json::json;

fn call(tool: &str, task: &str) -> Call { Call { tool: tool.into(), args: json!({ "task": task }) } }

/// The call that asked, when the test is not about it.
fn asking() -> Call { call("add_root", "") }

#[test]
fn splits_only_explicitly_sequenced_requests_in_order() {
    use super::backlog::split_chained_request;

    assert_eq!(split_chained_request("elimina esto, luego haz esto, luego mergea esto, luego crea un agente en x proyecto"),
        ["elimina esto", "haz esto", "mergea esto", "crea un agente en x proyecto"]);
    assert_eq!(split_chained_request("abre el repo y después revisa el README; a continuación corre los tests, por último resume"),
        ["abre el repo", "revisa el README", "corre los tests", "resume"]);
    assert_eq!(split_chained_request("open the repo, then check the README, after that run tests, finally summarize"),
        ["open the repo", "check the README", "run tests", "summarize"]);
    for request in ["1) revisa el README 2) corre los tests", "1. revisa el README\n2. corre los tests"] {
        assert_eq!(split_chained_request(request), ["revisa el README", "corre los tests"], "{request}");
    }
    for request in ["crea un agente que revise el README", "crea 2 agentes en el repo, cada uno con su trabajo",
        "lanza una misión en ese otro repo", "crea un agente con la tarea «lee esto, luego corrige aquello»", "recuérdame esto después de comer"] {
        assert!(split_chained_request(request).len() <= 1, "{request}");
    }
}

#[test]
fn t9_feature_description_is_one_step_but_independent_commands_still_split() {
    use super::backlog::split_chained_request;
    let request = super::tests::T9_REQUEST;
    assert_eq!(split_chained_request(request), [request]);
    assert_eq!(split_chained_request("elimina X, luego haz Y, luego mergea Z, luego crea un agente"),
        ["elimina X", "haz Y", "mergea Z", "crea un agente"]);
}

#[test]
fn model_tasks_are_optional_and_do_not_invalidate_the_reply() {
    use super::protocol::{leaked_native_tools, parse_reply};
    for invalid in [json!(null), json!(42), json!({"unexpected": true})] {
        let raw = json!({"say": "Listo.", "tasks": invalid}).to_string();
        let reply = parse_reply(&raw);
        assert_eq!(reply.say, "Listo.");
        assert!(reply.tasks.is_empty());
        assert!(!leaked_native_tools(&raw));
    }
    let raw = r#"{"tasks":["paso dos",false,"paso tres"]}"#;
    assert_eq!(parse_reply(raw).tasks, ["paso dos", "paso tres"]);
    assert!(!leaked_native_tools(raw));
    assert!(!leaked_native_tools(r#"{"tasks":"#));
}

#[test]
fn it_keeps_the_action_calls_in_order_and_numbers_them_after_the_one_that_asked() {
    let later = [call("read_file", ""), call("start_agent", "uno"), call("git_status", ""), call("message_agent", "dos")];
    let mut backlog = Backlog::after_ask("la petición", Some("codex-only"), &asking(), &later, &[], &[]).expect("two actions wait");
    assert_eq!((backlog.request.as_str(), backlog.profile.as_deref()), ("la petición", Some("codex-only")));
    let (first, place, total) = backlog.next().unwrap();
    assert_eq!((first.tool.as_str(), first.text("task").as_str(), place, total), ("start_agent", "uno", 2, 3), "the read-only calls are not queued");
    let (second, place, total) = backlog.next().unwrap();
    assert_eq!((second.tool.as_str(), second.text("task").as_str(), place, total), ("message_agent", "dos", 3, 3));
    assert!(backlog.next().is_none() && !backlog.has_calls() && !backlog.unfinished());
}

#[test]
fn a_reply_that_leaves_nothing_to_do_keeps_no_backlog() {
    assert!(Backlog::after_ask("x", None, &asking(), &[], &[], &[]).is_none());
    assert!(Backlog::after_ask("x", None, &asking(), &[call("read_file", ""), call("search", "")], &[], &[]).is_none(), "only reads came after");
    let blocked = [("start_agent".to_owned(), "Bloqueado por seguridad: toca credenciales".to_owned())];
    assert!(Backlog::after_ask("x", None, &asking(), &[], &blocked, &[]).is_none(), "a security block is never something to go back to");
    let refused = [("dispatch_mission".to_owned(), "esa carpeta no está dentro de tus raíces de trabajo".to_owned())];
    let backlog = Backlog::after_ask("x", None, &asking(), &[], &refused, &[]).expect("a refused action waits");
    assert_eq!(backlog.refused, refused);
    assert!(!backlog.has_calls() && backlog.unfinished());
    // The tool that asks got past what it was refused for earlier in the turn: nothing of it is left to go back to.
    assert!(Backlog::after_ask("x", None, &call("dispatch_mission", "agrega un test"), &[], &refused, &[]).is_none());
}

#[test]
fn calls_past_the_cap_are_not_queued_and_the_model_is_told_about_them() {
    let later: Vec<Call> = (0..MAX_QUEUED + 2).map(|n| call("start_agent", &format!("tarea {n}"))).collect();
    let mut backlog = Backlog::after_ask("x", None, &asking(), &later, &[], &[]).unwrap();
    assert!(backlog.unfinished() && backlog.refused.is_empty());
    let mut places = Vec::new();
    while let Some((queued, place, total)) = backlog.next() {
        assert_eq!(queued.text("task"), format!("tarea {}", places.len()), "in the reply's order");
        places.push((place, total));
        // A queued start that asks does not hide the ones that never got a place in the queue.
        backlog.asked(&queued.tool);
    }
    assert_eq!(places.len(), MAX_QUEUED);
    assert_eq!((places[0], places[MAX_QUEUED - 1]), ((2, MAX_QUEUED + 1), (MAX_QUEUED + 1, MAX_QUEUED + 1)));
    let seed = backlog.unfinished_seed().concat();
    assert_eq!(seed.lines().count(), 2, "{seed}");
    assert!(seed.contains(&format!("tarea {MAX_QUEUED}")) && seed.contains(&format!("tarea {}", MAX_QUEUED + 1)) && !seed.contains("tarea 0"), "{seed}");
    assert!(backlog.left_note().unwrap().contains(&format!("tarea {}", MAX_QUEUED + 1)));
}

#[test]
fn the_refused_list_follows_what_the_queued_calls_did() {
    let refused = [("dispatch_mission".to_owned(), "fuera de las raíces".to_owned())];
    let mut backlog = Backlog::after_ask("x", None, &asking(), &[call("start_agent", "uno")], &refused, &[]).unwrap();
    backlog.record("start_agent", "refused: no hay terminales");
    assert_eq!(backlog.refused.len(), 2);
    backlog.record("dispatch_mission", "Creé el worktree");
    assert_eq!(backlog.refused, [("start_agent".to_owned(), "no hay terminales".to_owned())], "a tool that ran is no longer refused");
    backlog.record("start_agent", "refused: Bloqueado por seguridad: no");
    assert!(backlog.refused.is_empty(), "a security block is not kept to go back to");
    backlog.record("stop_agent", "refused: no existe");
    backlog.asked("stop_agent");
    assert!(backlog.refused.is_empty(), "nor is a tool whose call is now a question to the user");
}

#[test]
fn the_notes_for_the_model_name_every_task_left_and_why_one_was_refused() {
    let refused = [("dispatch_mission".to_owned(), "esa carpeta no está dentro de tus raíces de trabajo.".to_owned())];
    let backlog = Backlog::after_ask("crea dos agentes", None, &asking(), &[call("start_agent", "ordena los imports"), call("message_agent", "avisa al otro")], &refused, &[]).unwrap();
    let left = backlog.left_note().unwrap();
    assert!(left.contains("«crea dos agentes»") && left.contains("start_agent") && left.contains("ordena los imports")
        && left.contains("message_agent") && left.contains("avisa al otro") && left.contains("dispatch_mission (se rechazó: esa carpeta"), "{left}");
    let handover = backlog.handover().concat();
    assert_eq!(handover.lines().count(), 3, "{handover}");
    assert!(handover.contains("not run yet: start_agent") && handover.contains("ordena los imports") && handover.contains("avisa al otro"), "{handover}");
    let seed = backlog.unfinished_seed().concat();
    assert!(seed.contains("still not done: dispatch_mission (esa carpeta no está dentro de tus raíces de trabajo)") && seed.contains("call dispatch_mission again now"), "{seed}");
}
