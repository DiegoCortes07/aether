//! Repeatable offline benchmarks for Aether's mind response pipeline.
//! Run with: `cargo test --lib mind_latency_bench -- --ignored --nocapture`
use super::*;
use crate::aether::dispatch::worktree_tests::{git, temp_repo};
use crate::aether::git_tools;
use crate::aether::mcp_bridge;
use crate::aether::native_turn::{NativeAnswer, NativeRequest, NativeRunner};
use crate::aether::prefetch;
use crate::aether::workspace::{Runner, SystemRunner};
use crate::assistant::native_api::{ApiNativeRunner, Wire};
use crate::persistence::{Memory, MissionBrief};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Stats {
    median_ms: f64,
    mean_ms: f64,
    min_ms: f64,
    max_ms: f64,
}

fn stats(mut samples: Vec<f64>) -> Stats {
    samples.sort_by(|a, b| a.total_cmp(b));
    let n = samples.len();
    let median_ms = if n % 2 == 1 { samples[n / 2] } else { (samples[n / 2 - 1] + samples[n / 2]) / 2.0 };
    let mean_ms = samples.iter().sum::<f64>() / n as f64;
    Stats { median_ms, mean_ms, min_ms: samples[0], max_ms: samples[n - 1] }
}

fn ms(d: Duration) -> f64 { d.as_secs_f64() * 1000.0 }

struct InstantNative {
    folder: String,
    runner_finished_at: Arc<Mutex<Option<Instant>>>,
}

impl NativeRunner for InstantNative {
    fn run_native(&self, req: &NativeRequest<'_>, _cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        let args: Vec<&str> = req.mcp_config["mcpServers"]["aether"]["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
        let mut client = mcp_bridge::Client::connect(args[2], args[4], Duration::from_secs(5)).expect("bridge auth");
        let _ = client.exchange(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}).to_string()).unwrap();
        let _ = client.exchange(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}).to_string()).unwrap();
        let _ = client.exchange(&json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"read_file","arguments":{"folder": self.folder, "path": "notes.md"}}}).to_string()).unwrap();
        drop(client);
        on_text("Respuesta lista.");
        *self.runner_finished_at.lock().unwrap() = Some(Instant::now());
        Ok(NativeAnswer { text: "Respuesta lista.".into(), model: "bench-native".into(), usage: None })
    }
}

fn bench_native_turn_overhead() -> Value {
    let dir = std::env::temp_dir().join(format!("aether-bench-native-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("notes.md"), "bench content\n").unwrap();
    let store = Arc::new(EventStore::new(100));
    let mut ev = AgentEvent::new(Agent::Claude, "bench-sess", crate::collector::now_ms(), Kind::Prompt);
    ev.project = Some(dir.to_string_lossy().into_owned());
    store.push(ev);
    let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::new()), prompts: Mutex::new(Vec::new()) });
    let assistant = Arc::new(Assistant::new(store, seq, None, Limits::default()));
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    assistant.set_memory(memory);
    let monitor = Arc::new(Monitor::new(Arc::new(|_| {})));
    let aether = Aether::with(assistant, monitor, Arc::new(|_| {}), Arc::new(SystemRunner), Duration::from_secs(60));
    aether.attach();
    aether.set_prefetch(false);

    let finished_at = Arc::new(Mutex::new(None));
    let folder = dir.to_string_lossy().into_owned();
    let runner: Arc<dyn NativeRunner> = Arc::new(InstantNative { folder, runner_finished_at: finished_at.clone() });
    aether.set_native_runner_for(Arc::new(move |_| Some(runner.clone())));

    let mut total_samples = Vec::new();
    let mut teardown_samples = Vec::new();
    for _ in 0..10 {
        *finished_at.lock().unwrap() = None;
        let t0 = Instant::now();
        let out = aether.say("lee las notas").expect("native say");
        let t_end = Instant::now();
        assert!(out.reply.contains("Respuesta lista."));
        let t_runner_end = finished_at.lock().unwrap().expect("runner timestamp");
        total_samples.push(ms(t_end.duration_since(t0)));
        teardown_samples.push(ms(t_end.duration_since(t_runner_end)));
    }
    let _ = std::fs::remove_dir_all(&dir);
    let total = stats(total_samples);
    let teardown = stats(teardown_samples);
    json!({
        "runs": 10,
        "total_median_ms": total.median_ms,
        "total_mean_ms": total.mean_ms,
        "total_min_ms": total.min_ms,
        "total_max_ms": total.max_ms,
        "teardown_median_ms": teardown.median_ms,
        "teardown_mean_ms": teardown.mean_ms,
        "teardown_min_ms": teardown.min_ms,
        "teardown_max_ms": teardown.max_ms,
    })
}

fn bench_git_status_and_runner() -> Value {
    let repo = temp_repo();
    let bare = repo.root.join("remote.git");
    git(&repo.root, &["init", "-q", "--bare", "-b", "main", &bare.to_string_lossy()]);
    git(&repo.repo, &["remote", "add", "origin", &bare.to_string_lossy()]);
    git(&repo.repo, &["push", "-q", "-u", "origin", "main"]);
    git(&repo.repo, &["remote", "set-head", "origin", "main"]);
    for i in 0..8 {
        let branch = format!("feat/bench-{i}");
        git(&repo.repo, &["checkout", "-q", "-b", &branch, "main"]);
        std::fs::write(repo.repo.join(format!("f{i}.txt")), format!("content {i}\n")).unwrap();
        git(&repo.repo, &["add", "-A"]);
        git(&repo.repo, &["commit", "-q", "-m", &format!("add f{i}")]);
    }
    git(&repo.repo, &["checkout", "-q", "main"]);
    std::fs::write(repo.repo.join("dirty.txt"), "uncommitted\n").unwrap();

    let mut runner_samples = Vec::new();
    let args: Vec<String> = ["rev-parse", "--short", "HEAD"].into_iter().map(str::to_owned).collect();
    for _ in 0..15 {
        let t0 = Instant::now();
        let (code, _) = SystemRunner.run("git", &args, &repo.repo).unwrap();
        assert_eq!(code, 0);
        runner_samples.push(ms(t0.elapsed()));
    }

    let mut status_samples = Vec::new();
    let stop = AtomicBool::new(false);
    for _ in 0..5 {
        let t0 = Instant::now();
        let v = git_tools::status(&SystemRunner, &repo.repo, false, &stop);
        assert_eq!(v["state"], "available");
        assert_eq!(v["unmergedBranches"]["count"], 8);
        status_samples.push(ms(t0.elapsed()));
    }
    let runner_s = stats(runner_samples);
    let status_s = stats(status_samples);
    json!({
        "system_runner_git_rev_parse": {
            "runs": 15,
            "median_ms": runner_s.median_ms,
            "mean_ms": runner_s.mean_ms,
            "min_ms": runner_s.min_ms,
            "max_ms": runner_s.max_ms,
        },
        "git_status_8_branches": {
            "runs": 5,
            "median_ms": status_s.median_ms,
            "mean_ms": status_s.mean_ms,
            "min_ms": status_s.min_ms,
            "max_ms": status_s.max_ms,
        }
    })
}

fn read_http_request(reader: &mut BufReader<&mut std::net::TcpStream>) -> Option<String> {
    let mut first = String::new();
    if reader.read_line(&mut first).ok()? == 0 { return None; }
    let mut content_len = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 { return None; }
        let trimmed = line.trim();
        if trimmed.is_empty() { break; }
        if let Some((k, v)) = trimmed.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut body = vec![0u8; content_len];
    reader.read_exact(&mut body).ok()?;
    String::from_utf8(body).ok()
}

fn bench_api_native_http_loop() -> Value {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(false).unwrap();
    let accepts = Arc::new(AtomicUsize::new(0));
    let requests = Arc::new(AtomicUsize::new(0));
    let bodies = Arc::new(Mutex::new(Vec::<Value>::new()));
    let stop_srv = Arc::new(AtomicBool::new(false));

    let srv_accepts = accepts.clone();
    let srv_requests = requests.clone();
    let srv_bodies = bodies.clone();
    let srv_stop = stop_srv.clone();
    let server = std::thread::spawn(move || {
        let mut step_in_turn = 0usize;
        while !srv_stop.load(Ordering::SeqCst) {
            let Ok((mut stream, _)) = listener.accept() else { break };
            if srv_stop.load(Ordering::SeqCst) { break; }
            srv_accepts.fetch_add(1, Ordering::SeqCst);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            loop {
                let mut reader = BufReader::new(&mut stream);
                let Some(body_str) = read_http_request(&mut reader) else { break };
                drop(reader);
                srv_requests.fetch_add(1, Ordering::SeqCst);
                if let Ok(v) = serde_json::from_str::<Value>(&body_str) {
                    srv_bodies.lock().unwrap().push(v);
                }
                let sse = if step_in_turn < 3 {
                    step_in_turn += 1;
                    concat!(
                        "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"role\":\"assistant\",\"content\":[],\"model\":\"claude-bench\",\"usage\":{\"input_tokens\":100}}}\n\n",
                        "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"tool_use\",\"id\":\"tu_1\",\"name\":\"read_file\",\"input\":{}}}\n\n",
                        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"folder\\\":\\\"/tmp\\\",\\\"path\\\":\\\"a.txt\\\"}\"}}\n\n",
                        "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
                        "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":20}}\n\n",
                        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
                    )
                } else {
                    step_in_turn = 0;
                    concat!(
                        "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"role\":\"assistant\",\"content\":[],\"model\":\"claude-bench\",\"usage\":{\"input_tokens\":100}}}\n\n",
                        "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
                        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Final answer\"}}\n\n",
                        "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
                        "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":10}}\n\n",
                        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
                    )
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{}",
                    sse.len(), sse
                );
                if stream.write_all(resp.as_bytes()).is_err() || stream.flush().is_err() { break; }
            }
        }
    });

    let dir = std::env::temp_dir().join(format!("aether-bench-api-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Arc::new(EventStore::new(100));
    let assistant = Arc::new(Assistant::new(store, Arc::new(Seq { replies: Mutex::new(VecDeque::new()), prompts: Mutex::new(Vec::new()) }), None, Limits::default()));
    assistant.set_memory(Arc::new(Memory::open_in_memory().unwrap()));
    let monitor = Arc::new(Monitor::new(Arc::new(|_| {})));
    let aether = Aether::with(assistant, monitor, Arc::new(|_| {}), Arc::new(SystemRunner), Duration::from_secs(60));
    aether.attach();
    aether.set_prefetch(false);

    let url = format!("http://{addr}/v1/messages");
    let runner: Arc<dyn NativeRunner> = Arc::new(ApiNativeRunner::new(
        Wire::Anthropic,
        Arc::new(|| Some("sk-ant-bench".to_owned())),
        &url,
        "claude-sonnet-4-6",
        None,
    ));
    aether.set_native_runner_for(Arc::new(move |_| Some(runner.clone())));

    let mut samples = Vec::new();
    for _ in 0..5 {
        let t0 = Instant::now();
        let out = aether.say("hola").expect("api native turn");
        assert!(out.reply.contains("Final answer"));
        samples.push(ms(t0.elapsed()));
    }
    stop_srv.store(true, Ordering::SeqCst);
    let _ = std::net::TcpStream::connect(addr);
    let _ = server.join();
    let _ = std::fs::remove_dir_all(&dir);

    let captured = bodies.lock().unwrap();
    let tool_cached = captured.first().and_then(|b| b["tools"].as_array()).and_then(|a| a.last()).is_some_and(|t| t.get("cache_control").is_some());
    let msg_cached = captured.iter().any(|b| {
        b["messages"].as_array().is_some_and(|msgs| {
            msgs.len() > 1 && msgs.last().and_then(|m| m["content"].as_array()).and_then(|c| c.last()).is_some_and(|blk| blk.get("cache_control").is_some())
        })
    });
    let s = stats(samples);
    json!({
        "runs": 5,
        "requests_total": requests.load(Ordering::SeqCst),
        "tcp_accepts_total": accepts.load(Ordering::SeqCst),
        "anthropic_tool_cache_control": tool_cached,
        "anthropic_multiturn_message_cache_control": msg_cached,
        "median_ms": s.median_ms,
        "mean_ms": s.mean_ms,
        "min_ms": s.min_ms,
        "max_ms": s.max_ms,
    })
}

fn bench_prefetch_find_by_name() -> Value {
    let dir = std::env::temp_dir().join(format!("aether-bench-prefetch-{}", uuid::Uuid::new_v4()));
    for d in 0..50 {
        let sub = dir.join(format!("pkg_{d:02}")).join("src");
        std::fs::create_dir_all(&sub).unwrap();
        for f in 0..50 {
            let name = match (d, f) {
                (12, 33) => "target_alpha.rs".to_owned(),
                (27, 19) => "target_beta.rs".to_owned(),
                (44, 41) => "target_gamma.rs".to_owned(),
                _ => format!("mod_{d:02}_{f:02}.rs"),
            };
            std::fs::write(sub.join(name), "pub fn f() {}\n").unwrap();
        }
    }
    let q = "¿Qué hacen target_alpha.rs, target_beta.rs y target_gamma.rs?";
    let mut samples = Vec::new();
    for _ in 0..10 {
        let t0 = Instant::now();
        let seeds = prefetch::seeds_in(q, &dir);
        assert!(seeds.len() >= 3);
        samples.push(ms(t0.elapsed()));
    }
    let _ = std::fs::remove_dir_all(&dir);
    let s = stats(samples);
    json!({
        "runs": 10,
        "files_in_tree": 2500,
        "median_ms": s.median_ms,
        "mean_ms": s.mean_ms,
        "min_ms": s.min_ms,
        "max_ms": s.max_ms,
    })
}

fn bench_pre_turn_setup_5k_events() -> Value {
    let dir = std::env::temp_dir().join(format!("aether-bench-5k-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Arc::new(EventStore::new(5_000));
    let now = crate::collector::now_ms();
    let folder = dir.to_string_lossy().into_owned();
    for i in 0..5_000u64 {
        let mut e = AgentEvent::new(Agent::Claude, &format!("sess-{}", i % 8), now.saturating_sub((5_000 - i) * 100), Kind::ToolStart);
        e.project = Some(folder.clone());
        e.tool = Some("read_file".into());
        e.detail = Some(format!("src/module_{}.rs — inspected line {}", i % 100, i));
        store.push(e);
    }
    let replies = vec![r#"{"say":"ok"}"#.to_owned(); 12];
    let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::from(replies)), prompts: Mutex::new(Vec::new()) });
    let assistant = Arc::new(Assistant::new(store, seq, None, Limits::default()));
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    for i in 0..12 {
        let _ = memory.mission_brief_save(&MissionBrief {
            id: format!("m{i:04x}"),
            created_ms: now.saturating_sub(60_000),
            slug: format!("mission-{i}"),
            branch: format!("aether/mission-{i}"),
            worktree: folder.clone(),
            objective: format!("Objective for mission {i}"),
            why: Some("reason".into()),
        });
    }
    assistant.set_memory(memory);
    let monitor = Arc::new(Monitor::new(Arc::new(|_| {})));
    let aether = Aether::with(assistant, monitor, Arc::new(|_| {}), Arc::new(SystemRunner), Duration::from_secs(60));
    aether.force_envelope.store(true, Ordering::SeqCst);
    aether.set_prefetch(false);

    let mut samples = Vec::new();
    let mut sub_events = Vec::new();
    let mut sub_target = Vec::new();
    let mut sub_world = Vec::new();
    let mut sub_proj = Vec::new();
    let mut sub_evidence = Vec::new();
    let snap = aether.snapshot.get();
    let missions_vec = aether.assistant.memory().map(|m| m.mission_briefs()).unwrap_or_default();
    let roots_vec = aether.roots();
    for _ in 0..3 {
        let t0 = Instant::now();
        let evs = aether.assistant.events();
        sub_events.push(ms(t0.elapsed()));
        let t1 = Instant::now();
        let _ = aether.bind_code_target_with("hola", None, &evs, &snap, &missions_vec, &roots_vec);
        sub_target.push(ms(t1.elapsed()));
        let t2 = Instant::now();
        let _ = aether.world_with_events(&snap, &evs, &roots_vec);
        sub_world.push(ms(t2.elapsed()));
        let t3 = Instant::now();
        let _ = aether.project_state.context("hola", &roots_vec, &evs);
        sub_proj.push(ms(t3.elapsed()));
        let t4 = Instant::now();
        let _ = context::evidence(&evs, &snap, None, "hola", now, &missions_vec);
        sub_evidence.push(ms(t4.elapsed()));
    }
    for _ in 0..10 {
        let t0 = Instant::now();
        let out = aether.say("hola").unwrap();
        assert_eq!(out.reply, "ok");
        samples.push(ms(t0.elapsed()));
    }
    let _ = std::fs::remove_dir_all(&dir);
    let s = stats(samples);
    json!({
        "runs": 10,
        "events": 5000,
        "median_ms": s.median_ms,
        "mean_ms": s.mean_ms,
        "min_ms": s.min_ms,
        "max_ms": s.max_ms,
        "breakdown_median_ms": {
            "events_clone": stats(sub_events).median_ms,
            "bind_code_target": stats(sub_target).median_ms,
            "world_with_events": stats(sub_world).median_ms,
            "project_state_context": stats(sub_proj).median_ms,
            "context_evidence": stats(sub_evidence).median_ms,
        }
    })
}

#[test]
#[ignore = "opt-in mind latency benchmark"]
fn mind_latency_baseline_suite() {
    let report = json!({
        "native_turn_overhead": bench_native_turn_overhead(),
        "git_and_runner": bench_git_status_and_runner(),
        "api_native_http_loop": bench_api_native_http_loop(),
        "prefetch_find_by_name": bench_prefetch_find_by_name(),
        "pre_turn_setup_5k_events": bench_pre_turn_setup_5k_events(),
    });
    println!("MIND_LATENCY_BENCH {}", serde_json::to_string_pretty(&report).unwrap());
}
