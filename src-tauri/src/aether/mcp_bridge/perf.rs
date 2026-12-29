//! Opt-in probes. Never run a subscribed CLI as part of the ordinary test suite.
use super::*;
use crate::aether::native_turn::{NativeRequest, NativeRunner};
use std::sync::Mutex;
use std::time::Instant;

fn report(name: &str, mut us: Vec<u128>) {
    us.sort_unstable();
    println!("PERF {name} n={} median_us={} p95_us={}", us.len(), us[us.len()/2], us[(us.len()*95).div_ceil(100)-1]);
}

#[test]
#[ignore = "offline: repeated file-backed project settings lookup"]
fn sqlite_lookup() {
    use crate::persistence::{Memory, autonomy::{Preset, Scope}};
    let dir = std::env::temp_dir().join(format!("aether-perf-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    {
        let db = Memory::open(&dir.join("perf.db")).unwrap();
        let global = crate::persistence::AutonomySettings { enabled: true, ..Default::default() };
        db.set_autonomy(&Scope::Global, global, "test", 0).unwrap();
        let expected = Preset::Dev.flags();
        for i in 0..20 {
            let folder = dir.join(format!("project-{i}"));
            db.set_autonomy(&Scope::Project(folder.to_string_lossy().into_owned()), expected, "test", i).unwrap();
        }
        let sub = dir.join("project-7").join("src");
        let mut times = Vec::new();
        for _ in 0..101 {
            let start = Instant::now();
            for _ in 0..20 {
                assert_eq!(db.effective_autonomy_for(sub.to_str()), expected);
            }
            times.push(start.elapsed().as_micros());
        }
        report("sqlite_20_lookups", times);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

struct Probe {
    proof: String,
    listed: Arc<AtomicBool>,
    called: Mutex<Option<Instant>>,
}

impl ToolHost for Probe {
    fn tools(&self) -> Vec<Value> {
        self.listed.store(true, Ordering::SeqCst);
        vec![json!({"name":"read_file","description":"Returns the current synthetic test value. No arguments.",
                    "inputSchema":{"type":"object","properties":{}}})]
    }
    fn call(&self, name: &str, _: Value) -> (String, bool) {
        if name != "read_file" { return ("Unknown probe".into(), true); }
        self.called.lock().unwrap().get_or_insert_with(Instant::now);
        (self.proof.clone(), false)
    }
}

fn with_bridge(run: impl FnOnce(Arc<Probe>, Value)) {
    let exe = std::path::PathBuf::from(std::env::var_os("AETHER_PERF_BIN").expect("set AETHER_PERF_BIN to aether-tui"));
    assert!(exe.is_absolute() && exe.is_file());
    let host = Arc::new(Probe {
        proof: format!("PROOF_{}", uuid::Uuid::new_v4().simple()),
        listed: Arc::new(AtomicBool::new(false)),
        called: Mutex::new(None),
    });
    with_test_host(&exe, host.clone(), |config| run(host, config));
}

/// The same private relay and teardown for every isolated live probe.
pub(in crate::aether) fn with_test_host<T>(exe: &Path, host: Arc<dyn ToolHost + Send + Sync>, run: impl FnOnce(Value) -> T) -> T {
    let (label, token) = (new_label(), new_token());
    let secret = SecretFile::create(&token).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let server = serve(&label, &token, host, stop.clone()).unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(mcp_config(exe, &label, secret.path()))));
    stop.store(true, Ordering::SeqCst);
    wake(&label);
    server.join().unwrap();
    result.unwrap_or_else(|e| std::panic::resume_unwind(e))
}

#[test]
#[ignore = "offline: requires the matching aether-tui binary"]
fn solitary_stdio() {
    use std::process::{Command, Stdio};
    with_bridge(|host, config| {
        let server = &config["mcpServers"][mcp_rpc::SERVER_NAME];
        let mut child = Command::new(server["command"].as_str().unwrap())
            .args(server["args"].as_array().unwrap().iter().map(|s| s.as_str().unwrap()))
            .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = io::BufReader::new(child.stdout.take().unwrap());
        let mut times = Vec::new();
        for id in 0..102 {
            let req = json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"read_file","arguments":{}}});
            let start = Instant::now();
            writeln!(stdin, "{req}").unwrap();
            let reply = read_line(&mut stdout).unwrap().unwrap();
            let us = start.elapsed().as_micros();
            assert!(reply.contains(&host.proof));
            if id != 0 { times.push(us); }
        }
        drop(stdin);
        assert!(child.wait().unwrap().success());
        report("solitary_stdio", times);
    });
}

#[test]
#[ignore = "live: two subscription turns, explicit AETHER_PERF_PROVIDER and isolated workspace required"]
fn live_pair() {
    let Ok(provider) = std::env::var("AETHER_PERF_PROVIDER") else { return };
    let host = crate::assistant::availability::Host::from_lookup(&|k| std::env::var_os(k));
    let dir_var = if provider == "opencode" { "AGENT_RADAR_ASSISTANT_OPENCODE_DIR" } else { "AGENT_RADAR_ASSISTANT_DIR" };
    let dir = std::path::PathBuf::from(std::env::var_os(dir_var).expect("set an isolated workspace"));
    assert!(dir.is_absolute() && !dir.exists(), "supply a fresh workspace");
    for turn in 1..=2 {
        let runner: Box<dyn NativeRunner> = match provider.as_str() {
            "agy" => Box::new(crate::assistant_agy::AgyProvider::detect().native_runner()),
            "opencode" => Box::new(crate::assistant_opencode::OpenCodeProvider::from_env().unwrap().native_runner()),
            "codex" => Box::new(crate::assistant_codex::OpenAiProvider::detect_with(&host).native_runner()),
            "claude" => Box::new(crate::assistant_claude::ClaudeProvider::detect_with(&host).native_runner()),
            _ => panic!("unsupported provider"),
        };
        with_bridge(|probe, config| {
            runner.watch_listing(&probe.listed);
            runner.attach_host(probe.clone());
            let req = NativeRequest {
                system: "Synthetic latency test. Only use the aether MCP server. No local files or other tools.",
                prompt: "Call the aether MCP tool read_file with {} once. Return only its PROOF_ value verbatim.",
                mcp_config: config, max_turns: 4, on_step: &|_| {}, idle: Duration::from_secs(90).into(),
                model: None, effort: None, images: &[],
            };
            let start = Instant::now();
            let result = runner.run_native(&req, &AtomicBool::new(false), &|_| {});
            let total = start.elapsed().as_millis();
            let answer = result.unwrap_or_else(|e| panic!("{provider}: {} {}", e.code, e.message));
            let tool = probe.called.lock().unwrap().expect("tool not called").duration_since(start).as_millis();
            assert!(answer.text.contains(&probe.proof), "missing fresh tool proof");
            println!("PERF {provider} model={} turn={turn} tool_ms={tool} total_ms={total} proof=ok", answer.model);
        });
    }
    crate::assistant_agy_native::clear_warm_pool();
    crate::assistant_opencode_native::clear_warm_pool();
}
