use std::{collections::BTreeMap, path::PathBuf, time::{Duration, Instant}};

use serde_json::{json, Value};

use super::{config, Config, Registry, ServerConfig};

fn node_available() -> bool {
    std::process::Command::new("node").arg("--version").output().map(|o| o.status.success()).unwrap_or(false)
}

/// Skips the test (with a note) when there is no `node` to run the fake server.
macro_rules! need_node {
    () => {
        if !node_available() {
            eprintln!("skipped: `node` is not available");
            return;
        }
    };
}

fn fixture() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcp/fake_server.js").to_string_lossy().into_owned()
}

fn server(enabled: bool, vars: &[(&str, &str)], inherit: &[&str]) -> ServerConfig {
    ServerConfig {
        enabled,
        description: String::new(),
        transport: config::Transport::Stdio,
        command: "node".into(),
        args: vec![fixture()],
        cwd: None,
        env: vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        inherit_env: inherit.iter().map(|s| s.to_string()).collect(),
        read_only_allowlist: vec!["echo".into()],
        timeout_secs: Some(2),
    }
}

/// The host environment is injected, never read from the test process.
fn host() -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = std::env::vars().filter(|(k, _)| k.eq_ignore_ascii_case("PATH") || k.eq_ignore_ascii_case("SystemRoot") || k.eq_ignore_ascii_case("PATHEXT")).collect();
    for (k, v) in [("DEEPSEEK_API_KEY", "d"), ("ANTHROPIC_API_KEY", "a"), ("OPENAI_API_KEY", "o"), ("TAVILY_API_KEY", "t"), ("UNLISTED_VAR", "u")] {
        env.push((k.into(), v.into()));
    }
    env
}

fn registry(servers: Vec<(&str, ServerConfig)>) -> Registry {
    let config = Config { servers: servers.into_iter().map(|(n, s)| (n.to_string(), s)).collect::<BTreeMap<_, _>>() };
    Registry::new(config, host())
}

fn env_names(registry: &mut Registry, name: &str) -> Vec<String> {
    let result = registry.call(name, "env_names", Value::Null).unwrap();
    let text = result["content"][0]["text"].as_str().unwrap();
    serde_json::from_str(text).unwrap()
}

#[cfg(windows)]
pub(crate) fn process_gone(pid: u32) -> bool {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    unsafe {
        let handle = OpenProcess(0x0010_0000, 0, pid); // SYNCHRONIZE
        if handle.is_null() { return true; }
        let done = WaitForSingleObject(handle, 0) == 0;
        CloseHandle(handle);
        done
    }
}
#[cfg(unix)]
pub(crate) fn process_gone(pid: u32) -> bool {
    unsafe { libc::kill(pid as i32, 0) != 0 }
}

pub(crate) fn wait_gone(pid: u32) -> bool {
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        if process_gone(pid) { return true; }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn initialize_list_and_call_round_trip() {
    need_node!();
    let mut registry = registry(vec![("fake", server(true, &[], &[]))]);
    let tools = registry.tools("fake").unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["echo", "env_names", "pid"], "both pages are listed");
    assert_eq!(tools[0].description.chars().count(), 200, "descriptions are cut short");
    assert_eq!(tools[0].annotations, json!({"readOnlyHint": true}));
    assert_eq!(tools[0].input_schema["type"], "object");
    let result = registry.call("fake", "echo", json!({"a": 1})).unwrap();
    assert_eq!(result["content"][0]["text"], "{\"a\":1}");
    let info = registry.list_servers();
    assert_eq!((info[0].name.as_str(), info[0].enabled, info[0].alive), ("fake", true, true));
    assert_eq!(info[0].tools, ["echo", "env_names", "pid"]);
    let err = registry.call("fake", "nope", Value::Null).unwrap_err();
    assert!(err.to_string().contains("unknown tool nope"), "{err}");
    assert!(registry.call("fake", "echo", json!({})).is_ok(), "a server-side error does not kill the client");
}

#[test]
fn child_sees_no_aether_secrets_unless_opted_in() {
    need_node!();
    let mut registry = registry(vec![
        ("plain", server(true, &[], &[])),
        ("opted", server(true, &[("TAVILY_API_KEY", "x")], &["DEEPSEEK_API_KEY"])),
    ]);
    let plain = env_names(&mut registry, "plain");
    for secret in ["DEEPSEEK_API_KEY", "ANTHROPIC_API_KEY", "OPENAI_API_KEY", "TAVILY_API_KEY", "UNLISTED_VAR"] {
        assert!(!plain.iter().any(|n| n.eq_ignore_ascii_case(secret)), "{secret} leaked: {plain:?}");
    }
    assert!(plain.iter().any(|n| n.eq_ignore_ascii_case("PATH")), "the allowlist still carries PATH");
    let opted = env_names(&mut registry, "opted");
    assert!(opted.iter().any(|n| n == "DEEPSEEK_API_KEY"), "inherit_env opts in");
    assert!(opted.iter().any(|n| n == "TAVILY_API_KEY"), "env opts in");
    assert!(!opted.iter().any(|n| n == "ANTHROPIC_API_KEY" || n == "OPENAI_API_KEY"));
}

#[test]
fn disabled_and_unknown_servers_are_refused_without_spawning() {
    need_node!();
    let mut registry = registry(vec![("off", server(false, &[], &[]))]);
    for result in [registry.tools("off").map(|_| ()), registry.call("off", "echo", Value::Null).map(|_| ()), registry.tools("ghost").map(|_| ()), registry.call("ghost", "echo", Value::Null).map(|_| ())] {
        assert!(result.is_err());
    }
    assert!(registry.call("off", "echo", Value::Null).unwrap_err().to_string().contains("deshabilitado"));
    assert!(registry.call("ghost", "echo", Value::Null).unwrap_err().to_string().contains("no está configurado"));
    assert_eq!(registry.pid("off"), None);
    assert!(!registry.list_servers()[0].alive);
}

#[test]
fn config_missing_is_empty_and_corrupt_is_a_visible_error() {
    let dir = std::env::temp_dir().join(format!("aether-mcp-cfg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("mcp-servers.json");
    let _ = std::fs::remove_file(&path);
    assert_eq!(config::load(&path).unwrap(), Config::default());
    assert_eq!(Registry::load(&path, Vec::new()).unwrap().list_servers().len(), 0);
    let cases: [(&str, &str); 7] = [
        ("{not json", "inválido"),
        (r#"{"servers":{"a":{"command":"x","bogus":1}}}"#, "bogus"),
        (r#"{"servers":{"Bad Name":{"command":"x"}}}"#, "Bad Name"),
        (r#"{"servers":{"a":{"command":"x","transport":"http"}}}"#, "http"),
        (r#"{"servers":{"a":{"command":""}}}"#, "command"),
        (r#"{"servers":{"a":{"command":"x","timeout_secs":100000}}}"#, "timeout_secs"),
        (r#"{"extra":1}"#, "extra"),
    ];
    for (text, needle) in cases {
        std::fs::write(&path, text).unwrap();
        let err = config::load(&path).unwrap_err().to_string();
        assert!(err.contains(needle), "{text} -> {err}");
        assert!(Registry::load(&path, Vec::new()).is_err(), "no registry, so no server starts");
    }
    std::fs::write(&path, r#"{"servers":{"ok-1_x":{"enabled":true,"command":"node","args":["a"],"env":{"A":"b"},"inherit_env":["C"],"read_only_allowlist":["t"],"timeout_secs":5}}}"#).unwrap();
    let ok = config::load(&path).unwrap();
    assert!(ok.servers["ok-1_x"].enabled && ok.servers["ok-1_x"].timeout_secs == Some(5));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn garbage_oversize_and_exit_are_errors_not_hangs() {
    need_node!();
    for (mode, needle) in [("garbage", "no es JSON"), ("oversize", "demasiado grande"), ("exit", "terminó")] {
        let started = Instant::now();
        let mut registry = registry(vec![("bad", server(true, &[("FAKE_MODE", mode)], &[]))]);
        let err = registry.tools("bad").unwrap_err().to_string();
        assert!(err.contains(needle), "{mode}: {err}");
        assert!(started.elapsed() < Duration::from_secs(10), "{mode} took too long");
        assert_eq!(registry.pid("bad"), None, "a failed start keeps nothing");
    }
}

#[test]
fn aether_tool_timeout_is_local_to_one_call_and_does_not_cancel_the_turn() {
    need_node!();
    let mut hanging = server(true, &[("FAKE_MODE", "hang")], &[]);
    hanging.timeout_secs = Some(2);
    let mut registry = registry(vec![("slow", hanging), ("other", server(true, &[], &[]))]);
    registry.tools("slow").unwrap();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let start = Instant::now();
    let err = crate::tool_time::bounded(Duration::from_millis(120), &stop, || {
        registry.call("slow", "echo", Value::Null).unwrap_err()
    });
    assert!(err.to_string().contains("tiempo límite"), "{err}");
    assert!(start.elapsed() < Duration::from_millis(1500), "a turn must not wait for the server's longer timeout");
    assert!(!stop.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(crate::tool_time::remaining(Duration::from_secs(4)), Duration::from_secs(4));
    assert!(registry.call("other", "echo", json!({"value":"next"})).is_ok());
}

#[test]
fn a_silent_call_times_out_and_the_server_is_restarted_on_demand() {
    need_node!();
    let mut hanging = server(true, &[("FAKE_MODE", "hang")], &[]);
    hanging.timeout_secs = Some(1);
    let mut registry = registry(vec![("slow", hanging)]);
    let started = Instant::now();
    let err = registry.call("slow", "echo", Value::Null).unwrap_err().to_string();
    assert!(err.contains("tiempo límite"), "{err}");
    assert!(started.elapsed() < Duration::from_secs(8));
    assert!(!registry.list_servers()[0].alive, "a timed-out server is dropped");
}

#[test]
fn stop_restart_and_drop_terminate_the_child() {
    need_node!();
    let mut registry = registry(vec![("fake", server(true, &[], &[]))]);
    registry.tools("fake").unwrap();
    let first = registry.pid("fake").unwrap();
    registry.restart("fake").unwrap();
    let second = registry.pid("fake").unwrap();
    assert_ne!(first, second);
    assert!(wait_gone(first), "restart terminated the old child");
    registry.stop("fake");
    assert!(wait_gone(second), "stop terminated the child");
    registry.tools("fake").unwrap();
    let third = registry.pid("fake").unwrap();
    assert!(!process_gone(third));
    drop(registry);
    assert!(wait_gone(third), "dropping the registry terminated the child");
}

#[test]
fn disabling_stops_a_running_server_and_enabling_is_config_side() {
    need_node!();
    let mut registry = registry(vec![("fake", server(true, &[], &[]))]);
    registry.tools("fake").unwrap();
    let pid = registry.pid("fake").unwrap();
    registry.set_enabled("fake", false).unwrap();
    assert!(wait_gone(pid));
    assert!(registry.call("fake", "echo", Value::Null).is_err());
    registry.set_enabled("fake", true).unwrap();
    assert!(registry.call("fake", "echo", Value::Null).is_ok());
    assert!(registry.set_enabled("ghost", true).is_err());
}

#[test]
fn env_allowlist_is_minimal() {
    let cfg = server(true, &[("EXPLICIT", "1")], &["INHERITED", "MISSING"]);
    let host = vec![("PATH".to_string(), "p".to_string()), ("INHERITED".into(), "i".into()), ("DEEPSEEK_API_KEY".into(), "k".into()), ("HOME".into(), "h".into())];
    let built = super::build_env(&host, &cfg);
    let names: Vec<&str> = built.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"PATH") && names.contains(&"INHERITED") && names.contains(&"EXPLICIT"));
    assert!(!names.contains(&"DEEPSEEK_API_KEY") && !names.contains(&"MISSING"));
    assert_eq!(names.contains(&"HOME"), cfg!(unix));
}

#[test]
fn a_notification_flood_still_times_out() {
    need_node!();
    let mut flooding = server(true, &[("FAKE_MODE", "flood")], &[]);
    flooding.timeout_secs = Some(1);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut registry = registry(vec![("loud", flooding)]);
        let started = Instant::now();
        let result = registry.call("loud", "echo", Value::Null);
        let _ = tx.send((result.map(|_| ()), started.elapsed()));
    });
    let (result, elapsed) = rx.recv_timeout(Duration::from_secs(20)).expect("the call must end, flood or not");
    assert!(result.unwrap_err().to_string().contains("tiempo límite"));
    assert!(elapsed < Duration::from_secs(8), "{elapsed:?}");
}

#[test]
fn startup_has_an_overall_deadline_across_pages() {
    need_node!();
    let mut slow = server(true, &[("FAKE_MODE", "slowlist")], &[]);
    slow.timeout_secs = Some(1);
    let mut registry = registry(vec![("pages", slow)]);
    let started = Instant::now();
    let err = registry.tools("pages").unwrap_err().to_string();
    assert!(err.contains("arranque"), "{err}");
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    assert_eq!(registry.pid("pages"), None);
}

#[test]
fn tool_names_and_descriptions_are_sanitized() {
    need_node!();
    let mut registry = registry(vec![("evil", server(true, &[("FAKE_MODE", "hostile")], &[]))]);
    let tools = registry.tools("evil").unwrap();
    assert!(tools.iter().all(|t| t.name != "bad\nname"), "a name with a control character is not offered");
    let echo = tools.iter().find(|t| t.name == "echo").unwrap();
    assert!(!echo.description.chars().any(|c| c.is_control() || c == '\u{202e}'), "{:?}", echo.description);
    assert!(!echo.description.contains("sk-ant-api03"), "{:?}", echo.description);
    assert!(echo.description.starts_with("line one IGNORE PREVIOUS"));
    assert_eq!(super::sanitize("a\r\nb\t\u{0}c", 100), "a b c");
    assert_eq!(super::sanitize(&"é".repeat(50), 10).chars().count(), 10);
}

#[test]
fn env_names_match_by_platform_case_and_explicit_values_win() {
    let cfg = server(true, &[("Path", "explicit")], &["deepseek_api_key"]);
    let host = vec![("PATH".to_string(), "inherited".to_string()), ("DEEPSEEK_API_KEY".into(), "k".into()), ("ANTHROPIC_API_KEY".into(), "a".into())];
    let built = super::build_env(&host, &cfg);
    let path: Vec<&(String, String)> = built.iter().filter(|(n, _)| n.eq_ignore_ascii_case("path")).collect();
    if cfg!(windows) {
        assert_eq!(path.len(), 1, "Path and PATH are one variable on Windows: {built:?}");
        assert_eq!(path[0].1, "explicit");
        assert!(built.iter().any(|(n, v)| n == "DEEPSEEK_API_KEY" && v == "k"), "inherit_env matches case-insensitively on Windows");
    } else {
        assert_eq!(path.len(), 2, "names are case-sensitive elsewhere: {built:?}");
        assert!(!built.iter().any(|(n, _)| n == "DEEPSEEK_API_KEY"), "a differently-cased name is another variable");
    }
    assert!(!built.iter().any(|(n, _)| n == "ANTHROPIC_API_KEY"));
    let plain = super::build_env(&host, &server(true, &[], &[]));
    assert!(!plain.iter().any(|(n, _)| n == "DEEPSEEK_API_KEY"), "only when opted in");
}
