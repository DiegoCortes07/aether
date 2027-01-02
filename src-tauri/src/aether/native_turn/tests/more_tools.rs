//! `more_tools`: the groups a turn does not list, and what turning one on changes.
use super::*;

#[test]
fn action_catalog_matches_the_requested_operation_without_narrowing_research() {
    for (request, include, omit) in [
        ("Ejecuta el comando git --version", "run_operation", "dispatch_mission"),
        ("mata al agente que estas intentando enviar a la VM", "cloud_machine", "search"),
        ("Detén al agente de la VM. Usa el registro local primero.", "cloud_machine", "stop_agent"),
        ("Detén al agente local que revisaba la VM", "stop_agent", ""),
        ("¿Cómo funciona el chat de Aether?", "search", ""),
        ("Crea un agente para el parser, después sube la rama", "publish_branches", ""),
    ] {
        let fake = Arc::new(Fake::new(move |mcp, _, _| {
            let names = mcp.names();
            assert!(names.iter().any(|n| n == include) && !names.iter().any(|n| n == omit), "{request}: {names:?}");
            answer("¿En qué proyecto?")
        }));
        let (r, _) = branch_rig(&[ENVELOPE_SAY], true, &fake);
        r.aether.say(request).unwrap();
    }
}

#[test]
fn action_catalog_starts_small_and_can_recover_the_other_allowed_tools() {
    let fake = Arc::new(Fake::new(|mcp, _, _| {
        let before = mcp.names();
        for name in ["dispatch_mission", "recommend_agent", "start_agent", "more_tools", "ask_user"] {
            assert!(before.iter().any(|n| n == name), "{name}: {before:?}");
        }
        assert!(!before.iter().any(|n| matches!(n.as_str(), "search" | "run_operation" | "git_status")));
        let (text, failed) = mcp.call("more_tools", json!({}));
        assert!(!failed && text.contains("read_file"), "{text}");
        assert!(text.contains("Grupos ocultos") && text.contains("integracion"));
        let after = mcp.names();
        println!("launch catalog: {} tools initially, {} after expansion", before.len(), after.len());
        assert!(after.starts_with(&before) && after.iter().any(|n| n == "read_file"));
        assert!(!after.iter().any(|n| n == "worktrees_integrate_apply"));
        let (reply, failed) = mcp.call("run_operation", json!({"command":"echo no"}));
        assert!(failed && reply.contains("dispatch_mission"), "{reply}");
        answer("¿Qué tarea quieres que haga el agente?")
    }));
    let (r, _) = branch_rig(&[ENVELOPE_SAY], true, &fake);
    r.aether.say("puedes enviar otro agente, encargado solo de probar aether").unwrap();
    let prompt = fake.seen().prompt;
    assert!(prompt.contains("dispatch_mission") && !prompt.contains("files: search"), "{prompt}");
}

fn group(mcp: &mut Mcp, name: &str) -> (String, bool) { mcp.call("more_tools", json!({"group": name})) }

/// The groups the schema names, in its order.
fn groups(mcp: &mut Mcp) -> Vec<String> {
    let listed = mcp.list();
    let tools = listed.last().unwrap()["result"]["tools"].as_array().unwrap().clone();
    let more = tools.iter().find(|t| t["name"] == "more_tools").expect("always listed");
    more["inputSchema"]["properties"]["group"]["enum"].as_array().unwrap().iter().map(|g| g.as_str().unwrap().to_owned()).collect()
}

#[test]
fn it_names_the_hidden_groups_and_turns_one_on_at_the_end_of_the_list() {
    let r = rig(true);
    let fake = Fake::new(|mcp, _, _| {
        let before = mcp.names();
        assert!(!before.iter().any(|n| n == "worktrees_integrate_plan"));
        let (text, failed) = mcp.call("more_tools", json!({}));
        assert!(!failed && text.contains("- integracion: ") && text.contains("worktrees_integrate_plan") && text.contains("- github: "), "{text}");
        let out = mcp.rpc("tools/call", json!({"name": "more_tools", "arguments": {"group": "integracion"}}));
        assert_eq!(out.len(), 2, "the client hears that the list grew with the answer itself: {out:?}");
        assert_eq!(out[0], json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}));
        let text = out[1]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("Grupo «integracion» encendido") && text.contains("worktrees_integrate_apply") && text.contains("more_tools {\"call\""), "{text}");
        assert!(!text.contains("call_mcp_tool"), "that is how only one engine calls: {text}");
        let after = mcp.names();
        assert!(after.starts_with(&before), "what was listed stays the same, for the prompt cache");
        assert!(after[before.len()..].iter().any(|n| n == "worktrees_integrate_plan"), "{after:?}");
        assert_eq!(mcp.list().len(), 1, "once");
        let (text, _) = mcp.call("more_tools", json!({}));
        assert!(!text.contains("- integracion: "), "it is not hidden any more: {text}");
        answer("listo")
    });
    r.aether.native_turn(&input("hola", ""), &fake).unwrap();
    assert_eq!(tool_starts(&r), 0, "turning a group on is no action");
}

#[test]
fn every_group_brings_tools_and_an_unknown_one_says_which_there_are() {
    let r = rig(true);
    let fake = Fake::new(|mcp, _, _| {
        let groups = groups(mcp);
        assert_eq!(groups.len(), 10);
        for name in groups.iter().filter(|name| *name != "encargos") {
            let (text, failed) = group(mcp, name);
            assert!(!failed && text.contains(&format!("Grupo «{name}» encendido")), "{text}");
        }
        let (text, failed) = group(mcp, "encargos");
        assert!(failed && text.contains("es solo para el chat donde escribe el usuario"), "{text}");
        let names = mcp.names();
        for tool in ["resolve_worktree_conflicts", "ask_mission_agent", "hidden_agents", "resume_agent", "dispatch_pipeline", "workbench_start", "pr_status", "cloud_machine"] {
            assert!(names.iter().any(|n| n == tool), "{tool}: {names:?}");
        }
        let (text, failed) = group(mcp, "cohetes");
        assert!(failed && text.starts_with("refused: [arguments] ") && groups.iter().all(|name| text.contains(name)), "{text}");
        answer("listo")
    });
    r.aether.native_turn(&input("hola", ""), &fake).unwrap();
}

#[test]
fn the_chat_of_the_user_can_turn_on_the_orders() {
    let mut r = rig(false);
    Arc::get_mut(&mut r.aether).unwrap().host_access = HostAccess::Interactive;
    r.aether.attach();
    let fake = Fake::new(|mcp, _, _| {
        assert!(!mcp.names().iter().any(|name| name == "start_order"), "nothing in these words asks for one");
        let (text, failed) = group(mcp, "encargos");
        assert!(!failed && text.contains("Grupo «encargos» encendido"), "{text}");
        let names = mcp.names();
        for tool in ["start_order", "order_tell"] { assert!(names.iter().any(|name| name == tool), "{tool}: {names:?}"); }
        answer("listo")
    });
    r.aether.native_turn(&input("hola", ""), &fake).unwrap();
}

#[test]
fn a_call_through_it_is_the_same_call_with_the_same_gate() {
    let r = rig(true);
    let aether = r.aether.clone();
    let fake = Fake::new(move |mcp, _, _| {
        let (text, failed) = mcp.call("more_tools", json!({"call": {"tool": "hidden_agents", "args": {}}}));
        assert!(!failed, "{text}");
        for call in [json!({}), json!({"tool": "more_tools", "args": {}}), json!({"tool": "hidden_agents", "args": [1]}), json!("hidden_agents")] {
            let (text, failed) = mcp.call("more_tools", json!({"call": call}));
            assert!(failed && text.starts_with("refused: [arguments] "), "{call}: {text}");
        }
        aether.restrict_fixture(true);
        let (text, failed) = mcp.call("more_tools", json!({"call": {"tool": "message_agent", "args": {"target": "t-1", "text": "hola"}}}));
        assert!(failed && text == format!("refused: {READ_ONLY_REFUSAL}"), "it opens nothing that was closed: {text}");
        for name in groups(mcp) { group(mcp, &name); }
        assert!(mcp.names().iter().all(|n| !is_mutating(n)), "a turn that only reads gets only what reads");
        answer("listo")
    });
    r.aether.native_turn(&input("hola", ""), &fake).unwrap();
    let started: Vec<String> = r.events().into_iter().filter_map(|e| match e { AetherEvent::ToolStart { tool, .. } => Some(tool), _ => None }).collect();
    assert_eq!(started, ["hidden_agents"], "the chat and the audit see the tool, not the way to it");
}

#[test]
fn focus_launch_hides_recommend_agent_and_suggest_replies_when_picker_is_active() {
    let fake = Arc::new(Fake::new(|mcp, _, _| {
        let before = mcp.names();
        for name in ["dispatch_mission", "start_agent", "more_tools", "ask_user"] {
            assert!(before.iter().any(|n| n == name), "{name}: {before:?}");
        }
        assert!(!before.iter().any(|n| n == "recommend_agent"), "picker-active Focus::Launch must omit recommend_agent: {before:?}");
        assert!(!before.iter().any(|n| n == "suggest_replies"), "Focus::Launch must omit suggest_replies: {before:?}");
        answer("¿Qué tarea quieres que haga el agente?")
    }));
    let (r, _) = branch_rig(&[ENVELOPE_SAY], true, &fake);
    r.aether.enable_launch_selection();
    r.aether.say("puedes enviar otro agente, encargado solo de probar aether").unwrap();
    let prompt = fake.seen().prompt;
    assert!(prompt.contains("Round 1") && prompt.contains("dispatch_mission") && prompt.contains("handoff"), "{prompt}");
}

#[test]
fn more_tools_accepts_english_group_aliases_and_unwraps_opaque_args() {
    let r = rig(true);
    let fake = Fake::new(|mcp, _, _| {
        for (alias, canonical) in [("worktrees", "integracion"), ("cloud", "nube"), ("missions", "misiones")] {
            let (text, failed) = group(mcp, alias);
            assert!(!failed && text.contains(&format!("Grupo «{canonical}» encendido")), "{alias}: {text}");
        }
        let (text1, failed1) = mcp.call("more_tools", json!({"call": {"tool": "hidden_agents", "args": {"_opaque": "{}"}}}));
        assert!(!failed1, "string _opaque must unwrap cleanly: {text1}");
        let (text2, failed2) = mcp.call("more_tools", json!({"call": {"tool": "hidden_agents", "args": {"_opaque": {}}}}));
        assert!(!failed2, "object _opaque must unwrap cleanly: {text2}");
        answer("listo")
    });
    r.aether.native_turn(&input("hola", ""), &fake).unwrap();
}
