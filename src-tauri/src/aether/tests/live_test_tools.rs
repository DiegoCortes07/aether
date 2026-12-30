use super::*;
use crate::assistant::{Limits, Provider, ProviderReply};
use crate::persistence::Memory;
use std::collections::VecDeque;

struct Script(Mutex<VecDeque<String>>);
impl Provider for Script {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "live-test-fixture".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
        Ok(ProviderReply {
            response: self.0.lock().unwrap().pop_front().expect("unexpected provider call"),
            model: self.model(),
            usage: None,
        })
    }
}

fn rig(replies: Vec<String>) -> (Arc<Aether>, Arc<Memory>, Arc<Mutex<Vec<AetherEvent>>>) {
    let provider = Arc::new(Script(Mutex::new(replies.into())));
    let store = Arc::new(crate::store::EventStore::new(100));
    let assistant = Arc::new(Assistant::new(store, provider, None, Limits::default()));
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    assistant.set_memory(memory.clone());
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let monitor = Arc::new(Monitor::new(Arc::new(|_| {})));
    let aether = Aether::with(assistant, monitor, Arc::new(move |e| sink.lock().unwrap().push(e.clone())), Arc::new(workspace::SystemRunner), Duration::from_secs(60));
    (aether, memory, events)
}

fn call(tool: &str, args: serde_json::Value) -> serde_json::Value { serde_json::json!({ "tool": tool, "args": args }) }

#[test]
fn live_test_proposes_one_exact_ordered_card_and_voice_or_denial_does_not_start_it() {
    let large_value = ["long visible text"; 12].join(" ");
    let url = format!("http://127.0.0.1:9527/{large}", large = "p".repeat(320));
    let steps: Vec<_> = (1..=20).map(|step| {
        let (label, value) = match step {
            1 => ("Primera comprobación".into(), large_value.clone()),
            20 => ("Última comprobación".into(), "ORIGINAL END".into()),
            _ => (format!("Comprobación {step}"), large_value.clone()),
        };
        serde_json::json!({"label": label, "action":"html_contains", "value":value})
    }).collect();
    let plan = serde_json::json!({"target":"web", "url": url, "steps":steps});
    let reply = serde_json::json!({"say":"", "calls":[call("live_test_plan", plan.clone()), call("live_test_plan", plan)]});
    let (aether, memory, events) = rig(vec![reply.to_string(), r#"{"say":"El chat sigue disponible."}"#.into()]);
    aether.say("Prueba esa web y comprueba los dos textos").unwrap();
    let all_cards: Vec<_> = events.lock().unwrap().iter().filter_map(|event| match event {
        AetherEvent::Confirm { title, parts, .. } => {
            assert!(parts.iter().all(|part| part.text.len() <= 2_000), "this UI must not truncate a plan part");
            Some((title.clone(), parts.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n")))
        }
        _ => None,
    }).collect();
    assert_eq!(all_cards.len(), 1, "{all_cards:?}");
    let (title, card) = &all_cards[0];
    assert_eq!(title, "aether_live_test");
    assert!(card.contains("web") && card.contains(&url) && card.contains(&large_value), "{card}");
    assert_eq!(card.matches("html_contains").count(), 20, "{card}");
    assert!(card.find("Primera comprobación").unwrap() < card.find("Última comprobación").unwrap(), "{card}");
    assert!(card.contains("ORIGINAL END"), "{card}");
    assert!(aether.say_with("sí", true).unwrap().reply.contains("teclado"));
    assert!(aether.say("no").unwrap().reply.contains("Cancelado"));
    assert_eq!(events.lock().unwrap().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 1);
    assert!(memory.audit_list(50).iter().all(|row| row.action_kind != "aether_live_test"));
    assert_eq!(aether.say("¿Podemos hablar de otra cosa?").unwrap().reply, "El chat sigue disponible.");
}

#[test]
fn live_test_status_stays_read_only_and_read_only_host_refuses_the_start() {
    let (aether, memory, events) = rig(vec![]);
    aether.restrict_fixture(true);
    let plan = Call { tool: "live_test_plan".into(), args: serde_json::json!({"target":"tui", "steps":[{"label":"menú", "action":"expect", "value":"AETHER"}]}) };
    assert!(matches!(aether.dispatch_call(&plan, "prueba el menú", None, None, 8000, None), ToolOutcome::Result(text) if text.contains(READ_ONLY_REFUSAL)));
    let status = Call { tool: "live_test_status".into(), args: serde_json::json!({}) };
    let ToolOutcome::Result(result) = aether.dispatch_call(&status, "cómo va", None, None, 8000, None) else { panic!("status must not ask") };
    let evidence: serde_json::Value = serde_json::from_str(&result).expect("typed live test evidence");
    assert!(evidence["state"].is_string() && evidence["preview"].as_str().unwrap_or("").contains("/live"), "{result}");
    assert!(evidence.get("screen").is_none() && evidence.get("url").is_none(), "{result}");
    assert!(events.lock().unwrap().iter().all(|e| !matches!(e, AetherEvent::Confirm { .. })));
    assert!(memory.audit_list(50).iter().all(|row| row.action_kind != "aether_live_test"));
}

#[test]
fn live_test_rejects_an_approval_flag_on_a_model_call() {
    let (aether, memory, events) = rig(vec![]);
    let plan = Call { tool: "live_test_plan".into(), args: serde_json::json!({"target":"tui", "approved":true, "steps":[{"label":"menú", "action":"expect", "value":"AETHER"}]}) };
    assert!(matches!(aether.run_tool(&plan, 8000), ToolOutcome::Result(text) if text.contains("refused:") && !text.contains("unknown tool")));
    assert!(events.lock().unwrap().iter().all(|e| !matches!(e, AetherEvent::Confirm { .. })));
    assert!(memory.audit_list(50).iter().all(|row| row.action_kind != "aether_live_test"));
}

#[test]
fn live_test_written_approval_starts_once_and_chat_continues_while_http_is_pending() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::time::Instant;

    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/fixture", listener.local_addr().unwrap());
    let plan = serde_json::json!({"target":"web", "url":url, "steps":[
        {"label":"Check fixture", "action":"html_contains", "value":"EXPECTED_LITERAL"}
    ]});
    let reply = serde_json::json!({"say":"", "calls":[call("live_test_plan", plan)]});
    let (aether, memory, _) = rig(vec![reply.to_string(), r#"{"say":"Puedo responder mientras tanto."}"#.into()]);
    aether.say("Comprueba la interfaz del fixture").unwrap();
    assert_eq!(listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    let approval = aether.say("sí").unwrap().reply;
    assert!(approval.contains("segundo plano") && approval.contains("/live"), "{approval}");
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            Err(err) => panic!("approved worker did not open the local fixture: {err}"),
        }
    };
    assert_eq!(aether.say("¿Podemos hablar de otra cosa?").unwrap().reply, "Puedo responder mientras tanto.");
    let status = Call { tool: "live_test_status".into(), args: serde_json::json!({}) };
    let observed = || {
        let ToolOutcome::Result(result) = aether.run_tool(&status, 8_000) else { panic!("status must not ask") };
        result
    };
    let active = observed();
    assert!(active.contains("Current: 1/1") && active.contains("Check fixture"), "{active}");
    assert!(!active.contains(&url) && !active.contains("EXPECTED_LITERAL"), "{active}");
    let note = Call { tool: "live_test_note".into(), args: serde_json::json!({"text":"Alinear el título"}) };
    let ToolOutcome::Result(result) = aether.dispatch_call(&note, "Anota: Alinear el título", None, None, 8_000, None) else { panic!("note should not start an operation") };
    assert!(!result.contains("refused") && observed().contains("Alinear el título"), "{result}");

    stream.set_nonblocking(false).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    let mut request = BufReader::new(&stream);
    loop {
        let mut line = String::new();
        if request.read_line(&mut line).unwrap() == 0 || line == "\r\n" { break; }
    }
    let body = "<main>EXPECTED_LITERAL raw untrusted response</main>";
    write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let finished = observed();
        if finished.contains("Finished: 1 passed") {
            assert!(!finished.contains("raw untrusted response"), "{finished}");
            break;
        }
        assert!(Instant::now() < deadline, "{finished}");
        std::thread::sleep(Duration::from_millis(5));
    }
    let persisted = memory.live_run(None).unwrap().unwrap();
    assert_eq!(persisted.steps[0].outcome, "passed");
    assert_eq!(persisted.notes[0].text, "Alinear el título");
    assert_eq!(persisted.notes[0].step, Some(0));
    let forgery = Call {tool:"live_test_note".into(), args:serde_json::json!({"text":"anotación inventada"})};
    assert!(matches!(aether.dispatch_call(&forgery,"¿Qué falló?", None,None,8000,None), ToolOutcome::Result(s) if s.contains("refused")));
    assert_eq!(memory.live_run(Some(persisted.header.id)).unwrap().unwrap().notes.len(), 1);
    let runs: Vec<_> = memory.audit_list(50).into_iter().filter(|row| row.action_kind == "aether_live_test").collect();
    assert_eq!(runs.len(), 1);
    assert!(runs[0].approved_by_user && runs[0].execution_status == "ok");
    assert!(!runs[0].payload.contains(&url) && !runs[0].payload.contains("EXPECTED_LITERAL"));
}

/// Model discovery is scoped per turn, with a read-only fallback if phrasing does not match.
#[test]
fn live_test_prompt_catalog_is_scoped_and_status_can_supply_the_plan_schema() {
    let ordinary = build_prompt("", &[], "Lee el recibo del agente", "", false);
    assert!(ordinary.contains(r#"{"tool":"live_test_status","args":{}} (schema)"#));
    assert!(!ordinary.contains("live_test_plan"));
    for request in [
        "Prueba esa web y comprueba los dos textos",
        "Comprueba la interfaz del fixture",
        "Watch the TUI while testing it",
    ] {
        let guide = crate::aether::live_test_tools::prompt_for(request);
        assert!(guide.contains(r#"{"tool":"live_test_plan""#), "{request}");
        assert!(guide.contains("html_contains") && guide.contains("written approval"), "{request}");
    }
    assert!(crate::aether::live_test_tools::prompt_for("¿Qué dice injected.rs en main-repo y hay recibos?").is_empty());

    let (aether, _, _) = rig(vec![]);
    let call = Call { tool: "live_test_status".into(), args: serde_json::json!({}) };
    let status = |budget: usize| {
        let ToolOutcome::Result(result) = aether.run_tool(&call, budget) else { panic!("status must not ask") };
        assert!(result.len() <= budget);
        serde_json::from_str::<serde_json::Value>(&result).unwrap()
    };
    assert!(status(8_000)["plan_schema"].as_str().unwrap().contains("live_test_plan"));
    assert!(status(256).get("plan_schema").is_none(), "a small budget keeps the status but omits the optional schema");
}
