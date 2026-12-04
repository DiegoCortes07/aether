//! `/mcp` (C6 T3 S5, S7): typed, no model call; lists what the engine reports and sends enable, disable and restart to it.
use super::*;
use crate::aether::{McpOverview, McpServerView};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::Mutex;

struct Mcp {
    overview: Mutex<McpOverview>,
    calls: Mutex<Vec<String>>,
    shutdowns: AtomicUsize,
    said: AtomicUsize,
}

impl Engine for Mcp {
    fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { self.said.fetch_add(1, Ordering::SeqCst); Ok(()) }
    fn cancel(&self) {}
    fn mcp_overview(&self) -> Option<McpOverview> {
        let o = self.overview.lock().unwrap();
        Some(McpOverview { path: o.path.clone(), error: o.error.clone(), servers: o.servers.iter().map(|s| McpServerView { name: s.name.clone(), description: s.description.clone(), enabled: s.enabled, alive: s.alive, crashed: s.crashed, tools: s.tools.clone() }).collect() })
    }
    fn mcp_set_enabled(&self, server: &str, on: bool) -> Result<String, String> {
        self.calls.lock().unwrap().push(format!("{} {server}", if on { "enable" } else { "disable" }));
        if server == "ghost" { Err("el servidor `ghost` no está en mcp-servers.json".into()) } else { Ok(format!("«{server}» ok")) }
    }
    fn mcp_restart(&self, server: &str) -> Result<Vec<String>, String> {
        self.calls.lock().unwrap().push(format!("restart {server}"));
        if server == "off" { Err("el servidor `off` está deshabilitado".into()) } else { Ok(vec!["echo".into(), "big".into()]) }
    }
    fn mcp_shutdown(&self) { self.shutdowns.fetch_add(1, Ordering::SeqCst); }
}

fn view(name: &str, enabled: bool, alive: bool, crashed: bool, tools: &[&str]) -> McpServerView {
    McpServerView { name: name.into(), description: format!("{name} sirve para algo"), enabled, alive, crashed, tools: tools.iter().map(|t| t.to_string()).collect() }
}

fn setup(overview: McpOverview) -> (Arc<Mcp>, Panel) {
    let engine = Arc::new(Mcp { overview: Mutex::new(overview), calls: Mutex::new(vec![]), shutdowns: AtomicUsize::new(0), said: AtomicUsize::new(0) });
    let (_tx, rx) = channel();
    (engine.clone(), Panel::new(engine, rx))
}

fn servers() -> McpOverview {
    McpOverview {
        path: Some("C:/data/mcp-servers.json".into()),
        error: None,
        servers: vec![view("fake", true, true, false, &["echo", "big"]), view("down", true, false, true, &[]), view("idle", true, false, false, &[]), view("off", false, false, false, &[])],
    }
}

fn last_output(panel: &Panel) -> (String, String) {
    match panel.log().entries().last() {
        Some(Entry::Output { title, body }) => (title.clone(), body.clone()),
        other => panic!("expected an output entry, got {other:?}"),
    }
}

#[test]
fn mcp_lists_servers_with_state_tools_and_the_config_path_without_starting_anything() {
    let (engine, mut panel) = setup(servers());
    panel.run_command("mcp");
    let (title, body) = last_output(&panel);
    assert_eq!(title, "MCP");
    assert!(body.contains("C:/data/mcp-servers.json"), "{body}");
    assert!(body.contains("fake · habilitado · vivo · 2 herramientas: echo, big"), "{body}");
    assert!(body.contains("down · habilitado · caído"), "{body}");
    assert!(body.contains("idle · habilitado · sin iniciar") && body.contains("/mcp restart idle"), "{body}");
    assert!(body.contains("off · deshabilitado") && !body.contains("off · deshabilitado ·"), "{body}");
    assert!(engine.calls.lock().unwrap().is_empty() && engine.said.load(Ordering::SeqCst) == 0, "a listing starts nothing and asks no model");
}

#[test]
fn mcp_shows_the_config_error_and_no_servers() {
    let mut o = servers();
    o.error = Some("mcp-servers.json inválido: x".into());
    o.servers.clear();
    let (_engine, mut panel) = setup(o);
    panel.run_command("mcp");
    let (_, body) = last_output(&panel);
    assert!(body.contains("mcp-servers.json inválido: x") && body.contains("C:/data/mcp-servers.json"), "{body}");
    let (_engine, mut empty) = setup(McpOverview { path: None, error: None, servers: vec![] });
    empty.run_command("mcp");
    assert!(last_output(&empty).1.contains("No hay servidores MCP configurados"));
}

#[test]
fn mcp_enable_disable_and_restart_go_to_the_engine_and_report() {
    let (engine, mut panel) = setup(servers());
    panel.run_command("mcp enable fake");
    assert_eq!(panel.note.as_deref(), Some("«fake» ok"));
    panel.run_command("mcp disable fake");
    panel.run_command("mcp disable ghost");
    assert!(panel.note.as_deref().unwrap().starts_with("No cambié nada: ") && panel.note.as_deref().unwrap().contains("ghost"));
    panel.run_command("mcp restart fake");
    assert_eq!(panel.note.as_deref(), Some("«fake» reiniciado: 2 herramientas (echo, big)."));
    panel.run_command("mcp restart off");
    assert!(panel.note.as_deref().unwrap().contains("deshabilitado"), "{:?}", panel.note);
    assert_eq!(*engine.calls.lock().unwrap(), ["enable fake", "disable fake", "disable ghost", "restart fake", "restart off"]);
    assert_eq!(engine.said.load(Ordering::SeqCst), 0, "no model call");
}

#[test]
fn mcp_with_a_wrong_form_shows_the_usage_and_does_nothing() {
    let (engine, mut panel) = setup(servers());
    for line in ["mcp enable", "mcp disable a b", "mcp add x", "mcp restart"] {
        panel.run_command(line);
        assert!(panel.note.as_deref().unwrap().starts_with("Uso: /mcp"), "{line}: {:?}", panel.note);
    }
    assert!(engine.calls.lock().unwrap().is_empty());
}

#[test]
fn closing_the_panel_ends_the_mcp_servers() {
    let (engine, mut panel) = setup(servers());
    assert!(panel.shutdown(Duration::from_millis(50)));
    assert_eq!(engine.shutdowns.load(Ordering::SeqCst), 1);
    drop(panel);
    assert_eq!(engine.shutdowns.load(Ordering::SeqCst), 2, "Drop runs the same shutdown");
}

#[test]
fn the_mcp_command_is_in_the_table_and_completes() {
    assert!(commands::find("mcp").is_some_and(|c| c.takes_args));
}
