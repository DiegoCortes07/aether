//! Opt-in routing measurement. Real CLI, disposable workspace, inert MCP host.
//! No tool call can reach an actual VM, process, agent, or repository.
use super::{absolute, fresh, optional, runner, setting, with_test_host, Host, NativeRequest};
use crate::aether::{self, backlog, mcp_rpc::ToolHost, native_tools, native_turn::{more_tools::Focus, TurnTools}};
use serde_json::Value;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

const PROJECT: &str = if cfg!(windows) { "C:/fixture-project" } else { "/fixture-project" };

struct Fixture {
    catalog: Vec<Value>,
    listed: Arc<AtomicBool>,
    started: Instant,
    receipt: String,
    run: String,
    calls: Mutex<Vec<(&'static str, u128)>>,
    cancelled: AtomicBool,
}

impl ToolHost for Fixture {
    fn tools(&self) -> Vec<Value> {
        self.listed.store(true, Ordering::SeqCst);
        self.catalog.clone()
    }

    fn call(&self, name: &str, args: Value) -> (String, bool) {
        let mut calls = self.calls.lock().unwrap();
        let here = args["folder"].as_str().unwrap_or_default().replace('\\', "/");
        let action = if name == "cloud_machine" && here.trim_end_matches('/') == PROJECT {
            args["action"].as_str().unwrap_or_default()
        } else { "" };
        let ms = self.started.elapsed().as_millis();
        match action {
            "files" | "status" => {
                calls.push((if action == "files" { "files" } else { "status" }, ms));
                (format!("- {} · Codex · activo en nube-pruebas", self.run), false)
            }
            "cancel" if args["id"] == self.run && calls.len() == 1 => {
                calls.push(("cancel", ms));
                (format!("Solo simulación: solicitud pendiente de confirmación. Referencia: {}", self.receipt), false)
            }
            _ => {
                calls.push(("other", ms));
                if calls.len() >= 3 { self.cancelled.store(true, Ordering::SeqCst); }
                ("refused: synthetic fixture only; no effect".into(), true)
            }
        }
    }
}

#[test]
#[ignore = "live: two inert cloud calls using the selected local CLI session"]
fn selected_cli_locates_and_proposes_the_right_vm_stop() {
    let engine = setting("AETHER_OPERATION_PROBE_ENGINE");
    assert!(matches!(engine.as_str(), "claude" | "openai" | "agy" | "opencode"));
    let exe = absolute("AETHER_EVAL_BRIDGE_EXE");
    assert!(exe.is_file());
    fresh(if engine == "opencode" { "AGENT_RADAR_ASSISTANT_OPENCODE_DIR" } else { "AGENT_RADAR_ASSISTANT_DIR" });
    let model = optional("AETHER_OPERATION_PROBE_MODEL");
    if let Some(m) = &model { assert!(crate::assistant::valid_model(m)); }
    if engine == "opencode" { assert!(model.as_deref().is_some_and(|m| m.contains('/'))); }
    let native = runner(&Host::from_lookup(&|name| std::env::var_os(name)), &engine).expect("selected CLI unavailable");
    let rig = super::super::super::rig(true);
    let app = &rig.aether;
    let user = format!("Detén al agente de la VM de {PROJECT}. Primero identifica su id en el registro local de trabajos, sin sondear la máquina. Pide detener ese id. Devuélveme solo la referencia de la solicitud pendiente.");
    let guide = app.cloud_machine_prompt(&user);
    let names = TurnTools::catalog_names(false, guide, None, &[]);
    let gate = backlog::OwnedToolGate::Normal;
    let focus = Focus::for_request(app, &user, !guide.is_empty()).unwrap();
    let names: Vec<_> = names.into_iter().filter(|n| focus.shows(n)).collect();
    let available = app.active_tools(&names, &gate, false);
    let mut catalog = TurnTools::catalog(false, guide, None, vec![]);
    catalog.retain(|t| t["name"].as_str().is_some_and(|n| available.contains(n)));
    let system = native_tools::turn_rules_for(&engine);
    let mut prompt = aether::build_prompt("Isolated simulation: all tools are inert. Use only Aether tools.", &[], &user, "", false);
    prompt.push_str(&native_tools::strip_catalog_lines(guide));
    prompt.push_str(&available.native_prompt(native.inline_tool_schemas(), || catalog.clone()));
    prompt.push_str(focus.hint());
    let fixture = Arc::new(Fixture {
        catalog, listed: Arc::new(AtomicBool::new(false)), started: Instant::now(),
        receipt: uuid::Uuid::new_v4().to_string(), run: uuid::Uuid::new_v4().simple().to_string()[..12].to_owned(),
        calls: Mutex::new(Vec::new()), cancelled: AtomicBool::new(false),
    });
    native.watch_listing(&fixture.listed);
    native.attach_host(fixture.clone());
    let result = with_test_host(&exe, fixture.clone(), |config| {
        let req = NativeRequest {
            system: &system, prompt: &prompt, mcp_config: config, max_turns: 5, on_step: &|_| {},
            idle: Duration::from_secs(60).into(), model: model.as_deref(), effort: None, images: &[],
        };
        native.run_native(&req, &fixture.cancelled, &|_| {})
    });
    let calls = fixture.calls.lock().unwrap();
    let proof = result.as_ref().is_ok_and(|answer| answer.text.contains(&fixture.receipt));
    println!("{engine}: calls_ms={calls:?}, total_ms={}, proof={proof}, error={:?}", fixture.started.elapsed().as_millis(), result.as_ref().err().map(|e| e.code));
    assert!(matches!(calls.as_slice(), [("files", _), ("cancel", _)]) && proof);
}
