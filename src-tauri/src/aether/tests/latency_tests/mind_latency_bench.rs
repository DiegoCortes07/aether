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
use crate::native_transcript::{NativeSource, NativeTranscriptStore};
use crate::persistence::{Memory, MissionBrief};
use crate::pi_transcript::TranscriptStore as PiTranscriptStore;
use crate::session_timeline::{Request as TimelineRequest, View as TimelineView};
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
        let pipe = args.windows(2).find(|w| w[0] == "--pipe").map(|w| w[1]).unwrap_or(args[2]);
        let token = if let Some(path) = args.windows(2).find(|w| w[0] == "--token-file").map(|w| w[1]) {
            mcp_bridge::read_token_file(std::path::Path::new(path)).expect("bridge token file")
        } else {
            args[4].to_owned()
        };
        let mut client = mcp_bridge::Client::connect(pipe, &token, Duration::from_secs(5)).expect("bridge auth");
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
        let _ = aether.project_state.context("hola", &roots_vec, &evs, &ambient::Ambient::Minimal);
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

fn synthetic_claude_session_jsonl(session_id: &str, turns: usize) -> String {
    let mut out = String::with_capacity(turns * 1800);
    for i in 0..turns {
        let tu_id = format!("toolu_{session_id}_{i:04}");
        let ts = format!("2026-12-10T10:{:02}:{:02}.123Z", (i / 60) % 60, i % 60);
        let user_line = json!({
            "type": "user",
            "uuid": format!("u-{i:04}"),
            "parentUuid": format!("a-{:04}", i.saturating_sub(1)),
            "sessionId": session_id,
            "cwd": "C:\\Users\\diego\\Aether",
            "timestamp": ts,
            "version": "2.1.0",
            "gitBranch": "main",
            "message": {
                "role": "user",
                "content": [
                    {
                        "type": "text",
                        "text": format!("Inspect module_{:02}.rs and verify call graph around step {i}. Make sure error paths and retries keep existing behavior.", i % 40)
                    }
                ]
            }
        });
        out.push_str(&user_line.to_string());
        out.push('\n');

        let asst_line = json!({
            "type": "assistant",
            "uuid": format!("a-{i:04}"),
            "parentUuid": format!("u-{i:04}"),
            "sessionId": session_id,
            "cwd": "C:\\Users\\diego\\Aether",
            "timestamp": ts,
            "message": {
                "id": format!("msg_{i:04}"),
                "role": "assistant",
                "model": "claude-sonnet-4-6",
                "content": [
                    {
                        "type": "thinking",
                        "thinking": format!("Checking file structure and tracing handler_{:02} for turn {i}.", i % 25),
                        "signature": "opaque-sig-abc123"
                    },
                    {
                        "type": "tool_use",
                        "id": tu_id,
                        "name": "Read",
                        "input": {
                            "file_path": format!("src-tauri/src/module_{:02}.rs", i % 40),
                            "offset": i * 10,
                            "limit": 120
                        }
                    }
                ]
            }
        });
        out.push_str(&asst_line.to_string());
        out.push('\n');

        let tr_line = json!({
            "type": "user",
            "uuid": format!("r-{i:04}"),
            "parentUuid": format!("a-{i:04}"),
            "sessionId": session_id,
            "timestamp": ts,
            "message": {
                "role": "user",
                "content": [
                    {
                        "type": "tool_result",
                        "tool_use_id": tu_id,
                        "content": [
                            {
                                "type": "text",
                                "text": format!("fn handle_step_{i}(ctx: &Context) -> Result<Output, Error> {{ /* {} */ Ok(Output::default()) }}", "x".repeat(260))
                            }
                        ]
                    }
                ]
            },
            "toolUseResult": {
                "type": "text",
                "file": {
                    "filePath": format!("src-tauri/src/module_{:02}.rs", i % 40),
                    "content": format!("line 1: fn handle_step_{i}() {{ /* {} */ }}", "y".repeat(180))
                }
            }
        });
        out.push_str(&tr_line.to_string());
        out.push('\n');

        if i % 5 == 0 {
            let prog_line = json!({
                "type": "progress",
                "uuid": format!("p-{i:04}"),
                "sessionId": session_id,
                "timestamp": ts,
                "data": {
                    "type": "agent_progress",
                    "message": {
                        "type": "assistant",
                        "message": {
                            "role": "assistant",
                            "content": [
                                {"type": "text", "text": format!("Subagent progress update for step {i}: checked 12 symbols with no regressions.")}
                            ]
                        }
                    }
                }
            });
            out.push_str(&prog_line.to_string());
            out.push('\n');
        }
    }
    out
}

fn synthetic_pi_session_jsonl(session_id: &str, turns: usize) -> String {
    let mut out = String::with_capacity(turns * 900);
    out.push_str(&json!({
        "type": "session",
        "id": session_id,
        "cwd": "C:\\Users\\diego\\Aether",
        "name": format!("Pi session {session_id}"),
        "timestamp": "2026-12-10T10:00:00.000Z"
    }).to_string());
    out.push('\n');
    for i in 0..turns {
        let ts = format!("2026-12-10T10:{:02}:{:02}.000Z", (i / 60) % 60, i % 60);
        out.push_str(&json!({
            "type": "message",
            "id": format!("m-u-{i:04}"),
            "timestamp": ts,
            "message": {
                "role": "user",
                "content": [{"type": "text", "text": format!("Check status of worker {i} and inspect diff in module_{:02}.rs", i % 30)}]
            }
        }).to_string());
        out.push('\n');
        out.push_str(&json!({
            "type": "message",
            "id": format!("m-a-{i:04}"),
            "timestamp": ts,
            "message": {
                "role": "assistant",
                "content": [
                    {"type": "toolCall", "id": format!("tc_{i:04}"), "name": "read", "arguments": {"path": format!("src/mod_{:02}.rs", i % 30)}},
                    {"type": "text", "text": format!("Reviewed module_{:02}.rs at step {i}: {}", i % 30, "z".repeat(200))}
                ]
            }
        }).to_string());
        out.push('\n');
    }
    out
}

fn bench_session_list_and_read() -> Value {
    let root = std::env::temp_dir().join(format!("aether-bench-sessions-{}", uuid::Uuid::new_v4()));
    let claude_root = root.join("claude-projects");
    let pi_root = root.join("pi-sessions");

    // 1. Build realistic Claude projects tree: 15 projects x (20 jsonl + 10 non-jsonl + 10 subagent jsonl) = 600 files
    let tiny_line = "{\"type\":\"user\",\"sessionId\":\"tiny\",\"message\":{\"role\":\"user\",\"content\":\"hi\"}}\n";
    for p in 0..15 {
        let proj = claude_root.join(format!("C--Users-diego-proj-{p:02}"));
        std::fs::create_dir_all(&proj).unwrap();
        for s in 0..20 {
            let sid = format!("10000000-0000-4000-8000-{p:04}{s:08}");
            std::fs::write(proj.join(format!("{sid}.jsonl")), tiny_line).unwrap();
            if s < 10 {
                std::fs::write(proj.join(format!("notes-{s:02}.txt")), "noise\n").unwrap();
                let sub = proj.join(&sid).join("subagents");
                std::fs::create_dir_all(&sub).unwrap();
                std::fs::write(sub.join(format!("agent-a{s:02}.jsonl")), tiny_line).unwrap();
            }
        }
    }

    // 2. Two large ~1.8 MiB Claude sessions for parallel index+tail & incremental append benchmarks
    let big_proj = claude_root.join("C--Users-diego-Aether");
    std::fs::create_dir_all(&big_proj).unwrap();
    let sess_a = "aaaaaaaa-1111-4000-8000-000000000001";
    let sess_b = "bbbbbbbb-2222-4000-8000-000000000002";
    let body_a = synthetic_claude_session_jsonl(sess_a, 450);
    let body_b = synthetic_claude_session_jsonl(sess_b, 450);
    let path_a = big_proj.join(format!("{sess_a}.jsonl"));
    let path_b = big_proj.join(format!("{sess_b}.jsonl"));
    std::fs::write(&path_a, &body_a).unwrap();
    std::fs::write(&path_b, &body_b).unwrap();

    // 3. Build realistic Pi sessions tree: 10 subdirs x 20 jsonl = 200 files + 2 larger ~350 KiB sessions
    for p in 0..10 {
        let sub = pi_root.join(format!("proj-{p:02}"));
        std::fs::create_dir_all(&sub).unwrap();
        for s in 0..20 {
            let pid = format!("pi-sess-{p:02}-{s:02}");
            let line = format!("{{\"type\":\"session\",\"id\":\"{pid}\",\"cwd\":\"C:\\\\Users\\\\diego\\\\proj-{p:02}\",\"name\":\"Task {s}\"}}\n");
            std::fs::write(sub.join(format!("{pid}.jsonl")), line).unwrap();
        }
    }
    let pi_big_dir = pi_root.join("aether");
    std::fs::create_dir_all(&pi_big_dir).unwrap();
    let pi_a = "pi-big-session-alpha";
    let pi_b = "pi-big-session-beta";
    std::fs::write(pi_big_dir.join(format!("{pi_a}.jsonl")), synthetic_pi_session_jsonl(pi_a, 350)).unwrap();
    std::fs::write(pi_big_dir.join(format!("{pi_b}.jsonl")), synthetic_pi_session_jsonl(pi_b, 350)).unwrap();

    let native_store = Arc::new(NativeTranscriptStore::new(vec![(NativeSource::Claude, claude_root.clone())]));
    let pi_store = Arc::new(PiTranscriptStore::new(vec![pi_root.clone()]));

    // Bench A: native session_list over 600+ files
    let mut claude_list_samples = Vec::new();
    for _ in 0..10 {
        let t0 = Instant::now();
        let res = native_store.list("claude", None, 50).unwrap();
        assert_eq!(res["state"], "available");
        assert!(res["sessions"].as_array().unwrap().len() >= 50);
        claude_list_samples.push(ms(t0.elapsed()));
    }

    let idx_req = TimelineRequest { view: TimelineView::Index, page_chars: 4000, ..TimelineRequest::default() };
    let tail_req = TimelineRequest { view: TimelineView::Text, tail: true, page_chars: 4000, ..TimelineRequest::default() };

    // Bench B: cold single native timeline parse (unique file each run to bypass cache)
    let mut claude_cold_samples = Vec::new();
    for r in 0..3 {
        let sid = format!("cccccccc-3333-4000-8000-00000000000{r}");
        let p = big_proj.join(format!("{sid}.jsonl"));
        std::fs::write(&p, &body_a).unwrap();
        let t0 = Instant::now();
        let (tl, _) = native_store.timeline("claude", &sid, None).unwrap().unwrap();
        assert!(tl.page(&idx_req)["entries"].as_u64().unwrap_or(0) > 200);
        claude_cold_samples.push(ms(t0.elapsed()));
        let _ = std::fs::remove_file(&p);
    }

    // Bench C: 4x parallel native timeline calls (2x session A + 2x session B, as prefetch does for index+tail)
    // Use unique files per run so each run measures cold parallel fan-out cleanly.
    let mut claude_parallel4_samples = Vec::new();
    let mut claude_revisit_a_samples = Vec::new();
    for r in 0..5 {
        let sa = format!("dddddddd-4444-4000-8000-0000000000a{r}");
        let sb = format!("eeeeeeee-5555-4000-8000-0000000000b{r}");
        let pa = big_proj.join(format!("{sa}.jsonl"));
        let pb = big_proj.join(format!("{sb}.jsonl"));
        std::fs::write(&pa, &body_a).unwrap();
        std::fs::write(&pb, &body_b).unwrap();

        let t0 = Instant::now();
        std::thread::scope(|scope| {
            let h1 = scope.spawn(|| native_store.timeline("claude", &sa, None).unwrap().unwrap().0.page(&idx_req));
            let h2 = scope.spawn(|| native_store.timeline("claude", &sa, None).unwrap().unwrap().0.page(&tail_req));
            let h3 = scope.spawn(|| native_store.timeline("claude", &sb, None).unwrap().unwrap().0.page(&idx_req));
            let h4 = scope.spawn(|| native_store.timeline("claude", &sb, None).unwrap().unwrap().0.page(&tail_req));
            assert!(h1.join().unwrap()["entries"].as_u64().unwrap_or(0) > 200);
            assert!(h2.join().unwrap()["entries"].as_u64().unwrap_or(0) > 200);
            assert!(h3.join().unwrap()["entries"].as_u64().unwrap_or(0) > 200);
            assert!(h4.join().unwrap()["entries"].as_u64().unwrap_or(0) > 200);
        });
        claude_parallel4_samples.push(ms(t0.elapsed()));

        // Follow-up read of Session A immediately after Session B (exposes 1-slot cache thrashing)
        let t1 = Instant::now();
        let (tl_a, _) = native_store.timeline("claude", &sa, None).unwrap().unwrap();
        assert!(tl_a.page(&idx_req)["entries"].as_u64().unwrap_or(0) > 200);
        claude_revisit_a_samples.push(ms(t1.elapsed()));

        let _ = std::fs::remove_file(&pa);
        let _ = std::fs::remove_file(&pb);
    }

    // Bench D: incremental append to live ~1.8 MiB Claude session
    let _ = native_store.timeline("claude", sess_a, None).unwrap().unwrap();
    let mut claude_append_samples = Vec::new();
    let append_chunk = synthetic_claude_session_jsonl(sess_a, 3);
    for _ in 0..5 {
        let mut f = std::fs::OpenOptions::new().append(true).open(&path_a).unwrap();
        f.write_all(append_chunk.as_bytes()).unwrap();
        f.flush().unwrap();
        drop(f);
        let t0 = Instant::now();
        let (tl, _) = native_store.timeline("claude", sess_a, None).unwrap().unwrap();
        assert!(tl.page(&tail_req)["entries"].as_u64().unwrap_or(0) > 200);
        claude_append_samples.push(ms(t0.elapsed()));
    }

    // Bench E: Pi list (202 files) and 4x parallel timeline read
    let mut pi_list_samples = Vec::new();
    for _ in 0..5 {
        let t0 = Instant::now();
        let sessions = pi_store.list().unwrap();
        assert!(sessions.len() >= 202);
        pi_list_samples.push(ms(t0.elapsed()));
    }
    let mut pi_parallel4_samples = Vec::new();
    for _ in 0..5 {
        let t0 = Instant::now();
        std::thread::scope(|scope| {
            let h1 = scope.spawn(|| pi_store.timeline(pi_a).unwrap().0.page(&idx_req));
            let h2 = scope.spawn(|| pi_store.timeline(pi_a).unwrap().0.page(&tail_req));
            let h3 = scope.spawn(|| pi_store.timeline(pi_b).unwrap().0.page(&idx_req));
            let h4 = scope.spawn(|| pi_store.timeline(pi_b).unwrap().0.page(&tail_req));
            assert!(h1.join().unwrap()["entries"].as_u64().unwrap_or(0) > 100);
            assert!(h2.join().unwrap()["entries"].as_u64().unwrap_or(0) > 100);
            assert!(h3.join().unwrap()["entries"].as_u64().unwrap_or(0) > 100);
            assert!(h4.join().unwrap()["entries"].as_u64().unwrap_or(0) > 100);
        });
        pi_parallel4_samples.push(ms(t0.elapsed()));
    }

    let _ = std::fs::remove_dir_all(&root);
    let cl = stats(claude_list_samples);
    let cc = stats(claude_cold_samples);
    let cp4 = stats(claude_parallel4_samples);
    let cra = stats(claude_revisit_a_samples);
    let ca = stats(claude_append_samples);
    let pl = stats(pi_list_samples);
    let pp4 = stats(pi_parallel4_samples);
    json!({
        "claude_session_bytes": body_a.len(),
        "claude_list_600_files": { "runs": 10, "median_ms": cl.median_ms, "mean_ms": cl.mean_ms, "min_ms": cl.min_ms, "max_ms": cl.max_ms },
        "claude_timeline_cold_single": { "runs": 3, "median_ms": cc.median_ms, "mean_ms": cc.mean_ms, "min_ms": cc.min_ms, "max_ms": cc.max_ms },
        "claude_timeline_4x_parallel": { "runs": 5, "median_ms": cp4.median_ms, "mean_ms": cp4.mean_ms, "min_ms": cp4.min_ms, "max_ms": cp4.max_ms },
        "claude_timeline_revisit_after_other": { "runs": 5, "median_ms": cra.median_ms, "mean_ms": cra.mean_ms, "min_ms": cra.min_ms, "max_ms": cra.max_ms },
        "claude_timeline_incremental_append": { "runs": 5, "median_ms": ca.median_ms, "mean_ms": ca.mean_ms, "min_ms": ca.min_ms, "max_ms": ca.max_ms },
        "pi_list_202_files": { "runs": 5, "median_ms": pl.median_ms, "mean_ms": pl.mean_ms, "min_ms": pl.min_ms, "max_ms": pl.max_ms },
        "pi_timeline_4x_parallel": { "runs": 5, "median_ms": pp4.median_ms, "mean_ms": pp4.mean_ms, "min_ms": pp4.min_ms, "max_ms": pp4.max_ms },
    })
}

#[test]
#[ignore = "opt-in session latency benchmark"]
fn session_latency_baseline_suite() {
    let report = bench_session_list_and_read();
    println!("SESSION_LATENCY_BENCH {}", serde_json::to_string_pretty(&report).unwrap());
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
        "session_list_and_read": bench_session_list_and_read(),
    });
    println!("MIND_LATENCY_BENCH {}", serde_json::to_string_pretty(&report).unwrap());
}
