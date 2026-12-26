//! A real conversation with the real AETHER, drawn as the user sees it: the engine, its tools, the permissions, the
//! missions' notices and the chat panel are the app's own. Its memory is a new one in RAM, its terminals live in a host of
//! their own and its only working root is the folder it is given, so the user's chats are never read nor written; Engram is not connected. Ignored
//! by default: it spends turns of the user's own subscription.
//!
//! ```text
//! AETHER_CHAT_SCRIPT=script.json AETHER_CHAT_OUT=<folder> AETHER_CHAT_CWD=<repository> AETHER_CHAT_EXE=<aether-tui.exe> \
//!   cargo test --lib chat_live -- --ignored --nocapture
//! ```
//!
//! - `AETHER_CHAT_SCRIPT`: a JSON array of what the user types, one line each. `!wait 60` waits that many seconds, `!enter`
//!   takes what the launch picker has marked (`!enter <model>`, that model), `!open` opens the last activity (Ctrl+O), and
//!   a line that starts with `/` is a command. `!approve-launch` types «sí» only for a single, safe OpenCode worktree
//!   card with the configured model in the test repository. It fails the test rather than answering a different prompt.
//! - `AETHER_CHAT_OUT`: where `NN.txt` (the whole chat after line NN), `NN-<agent>.txt` (the screen of each agent then)
//!   `NN-trace.json` (selected engine, observed model sequence, timings and tool names, no arguments) and `turns.json` go.
//! - `AETHER_CHAT_ENGINE`: `opencode` (default), `codex` or `claude`, via the selected CLI only. No provider fallback.
//! - `AETHER_CHAT_MODEL`: optional model of that engine. `AETHER_CHAT_SIZE`: the window, `130x60` by default.
//! - `AETHER_CHAT_EXE`: a built `aether-tui`, which serves the tools' bridge and the terminal host.
//! - `AETHER_CHAT_EVENTS`: JSON array of AgentEvents instead of personal feeds. Use `[]` for a reproducible empty radar.
//!   Without a fixture Codex and Claude start empty; only the original OpenCode mode can watch live feeds.
//!   Events do not grant working roots. The chat and launched agents still use real providers.
use super::{rail_frame, Panel, State};
use crate::tui::interface;
use crate::aether::{Aether, AetherEvent};
use crate::assistant::{availability::{tests_host, Host}, Assistant, Limits};
use crate::observer::{capture::Roots, data_root::DataRoot, headless::{Config, Headless}};
use crate::persistence::{AutonomySettings, Memory};
use crate::terminal::client::{ClientConfig, TerminalClient};
use std::path::PathBuf;
use std::sync::{mpsc::channel, Arc, Mutex};
use std::time::{Duration, Instant};

fn env(name: &str) -> Option<String> { std::env::var(name).ok().filter(|v| !v.trim().is_empty()) }

/// Every row of the chat that says something, as text.
fn screen(panel: &Panel, w: u16, h: u16) -> String {
    interface::set(interface::Interface::Rail);
    let buf = rail_frame(w, h, &State::default(), true, panel);
    interface::set(interface::Interface::Classic);
    let mut rows: Vec<String> = (0..buf.area.height)
        .map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect::<String>().trim_end().to_owned()).collect();
    rows.dedup_by(|a, b| a.is_empty() && b.is_empty());
    rows.join("\n")
}

/// Lets the panel follow the engine for `time`, or until its turn ends when `idle` is asked.
fn follow(panel: &mut Panel, time: Duration, idle: bool) -> bool {
    let start = Instant::now();
    let mut state = State::default();
    let mut picker = crate::tui::provider::Picker::default();
    while start.elapsed() < time {
        panel.poll();
        // The full TUI synchronizes the launch window after polling the panel, including at idle.
        if crate::tui::sync_launch_picker(&mut state, &mut picker, panel, true) { panel.poll(); }
        if idle && !panel.busy() { return true; }
        std::thread::sleep(Duration::from_millis(30));
    }
    !idle
}

fn live_engine(requested: Option<&str>) -> Option<(&'static str, &'static str)> {
    match requested.unwrap_or("opencode") {
        "opencode" => Some(("opencode", "opencode-go/deepseek-v4.1-flash")),
        "codex" => Some(("openai", crate::assistant_codex::DEFAULT_MODEL)),
        "claude" => Some(("claude", crate::assistant_claude::DEFAULT_MODEL)),
        _ => None,
    }
}

#[test]
fn live_chat_selects_only_the_requested_cli_and_preserves_the_opencode_default() {
    assert_eq!(live_engine(None), Some(("opencode", "opencode-go/deepseek-v4.1-flash")));
    assert_eq!(live_engine(Some("codex")), Some(("openai", crate::assistant_codex::DEFAULT_MODEL)));
    assert_eq!(live_engine(Some("claude")), Some(("claude", crate::assistant_claude::DEFAULT_MODEL)));
    for unknown in ["auto", "openai-api", "anthropic-api", "other"] {
        assert!(live_engine(Some(unknown)).is_none());
    }
}

#[test]
#[ignore = "talks to the real AETHER with the selected CLI and the user's subscription"]
fn chat_live() {
    let script: Vec<String> = serde_json::from_str(&std::fs::read_to_string(env("AETHER_CHAT_SCRIPT").expect("AETHER_CHAT_SCRIPT")).unwrap()).expect("a JSON array of lines");
    let out = PathBuf::from(env("AETHER_CHAT_OUT").expect("AETHER_CHAT_OUT"));
    let exe = PathBuf::from(env("AETHER_CHAT_EXE").expect("AETHER_CHAT_EXE: a built aether-tui"));
    let (engine, default) = live_engine(env("AETHER_CHAT_ENGINE").as_deref()).expect("a supported chat CLI");
    let model = env("AETHER_CHAT_MODEL").unwrap_or_else(|| default.into());
    let cwd = std::path::absolute(env("AETHER_CHAT_CWD").expect("AETHER_CHAT_CWD: the only working root")).unwrap();
    let (w, h) = env("AETHER_CHAT_SIZE").and_then(|s| s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))).unwrap_or((130u16, 60u16));
    std::fs::create_dir_all(&out).unwrap();
    let scratch = std::env::temp_dir().join(format!("aether-chat-live-{}", uuid::Uuid::new_v4()));
    let dir = |name: &str| { let p = scratch.join(name); std::fs::create_dir_all(&p).unwrap(); p };
    if env("AGENT_RADAR_ASSISTANT_OPENCODE_DIR").is_none() { std::env::set_var("AGENT_RADAR_ASSISTANT_OPENCODE_DIR", dir("opencode")); }
    std::env::set_var("AETHER_EVAL_BRIDGE_EXE", &exe);
    std::env::set_var("AGENT_RADAR_ASSISTANT_DIR", dir("assistant"));
    let host = Host::from_lookup(&|k| std::env::var_os(k));
    tests_host::set(host.clone());
    let events: Option<Vec<crate::model::AgentEvent>> = env("AETHER_CHAT_EVENTS").map(|file| {
        serde_json::from_slice(&std::fs::read(file).expect("AETHER_CHAT_EVENTS")).expect("a JSON array of AgentEvents")
    }).or_else(|| (engine != "opencode").then(Vec::new));
    // The observer and session_read use different sources. A fixture must isolate both.
    crate::aether::REAL_NATIVE_ROOTS.store(events.is_none(), std::sync::atomic::Ordering::SeqCst);
    let headless = Headless::start(&DataRoot::new(dir("data")).unwrap(), Config {
        addr: "127.0.0.1:0".into(),
        roots: Roots {
            claude: if events.is_some() { dir("claude") } else { crate::tailer::claude_projects_dir() },
            agy: vec![dir("agy")], codex: vec![dir("codex")], pi: vec![dir("pi")],
        },
        capture_text: true,
        usage_pollers: false,
        opencode: events.is_none(),
    }).expect("the in-process observer starts");
    for event in events.into_iter().flatten() { headless.events().push(event); }
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    memory.set_settings(&AutonomySettings::default(), 1).unwrap();
    memory.aether_add_root(&cwd.to_string_lossy(), 1).unwrap();
    let assistant = Arc::new(Assistant::new(headless.events_arc(), Arc::new(crate::assistant_agy::AgyProvider::detect()), None, Limits::from_env()));
    assistant.set_memory(memory.clone());
    // Register just the requested CLI. "openai" is Aether's Codex subscription
    // engine, not "openai-api". Keep the ordinary runner and its session policy.
    use crate::assistant::availability::{self, Availability};
    let runner: Arc<dyn crate::aether::native_turn::NativeRunner> = match engine {
        "openai" => {
            assert_eq!(availability::openai(&host), Availability::Ready, "Codex CLI not ready");
            let cli = Arc::new(crate::assistant_codex::OpenAiProvider::detect_with(&host));
            assistant.set_openai(cli.clone());
            Arc::new(cli.native_runner())
        }
        "claude" => {
            assert_eq!(availability::claude(&host), Availability::Ready, "Claude CLI not ready");
            let cli = Arc::new(crate::assistant_claude::ClaudeProvider::detect_with(&host));
            assistant.set_claude(cli.clone());
            Arc::new(cli.native_runner())
        }
        "opencode" => {
            let cli = Arc::new(crate::assistant_opencode::OpenCodeProvider::for_engine());
            assistant.set_opencode(cli.clone());
            Arc::new(cli.native_runner())
        }
        _ => unreachable!(),
    };
    let client = TerminalClient::new(ClientConfig { exe, base_dir: dir("host"), host_env: vec![] }, Arc::new(|_| {}));
    let terminals = Arc::new(crate::aether::eval_live::HostedTerminals { client });
    assistant.set_terminals(terminals.clone());
    assistant.set_engine(engine, false, 1).expect("a single CLI without fallback");
    let (selected, _) = assistant.set_engine_and_model(engine, &model, 1).expect("a model of the requested CLI");
    assert_eq!(selected.effective, engine);
    assert!(!selected.fallback);

    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let aether = Aether::with(assistant, Arc::new(crate::monitor::Monitor::new(Arc::new(|_| {}))),
        Arc::new(move |e: &AetherEvent| { let _ = tx.lock().unwrap().send(e.clone()); }), Arc::new(crate::aether::workspace::SystemRunner), Duration::from_secs(60));
    aether.attach();
    aether.set_quota_source(Arc::new(|| "Claude: 5 h 42 % usado, semana 9 % usado. Codex: semana 0 % usado. OpenCode Go: 5 h 0 % usado, semana 0 % usado, mes 22 % usado.".into()));
    aether.set_native_runner_for(Arc::new(move |id: &str| (id == engine).then(|| runner.clone())));
    aether.enable_launch_selection();
    // Match production: scripted unit tests turn prefetch off, this real conversation does not.
    aether.set_prefetch(true);
    // As the app does: an edit or a check of AETHER's own needs a conversation to be recorded in.
    aether.bind_last_conversation("chat-live");
    let mut panel = Panel::new(aether.clone(), rx);
    panel.set_console_events(aether.console_events());

    for (n, line) in script.iter().enumerate() {
        let start = Instant::now();
        let mut note = String::new();
        if let Some(secs) = line.strip_prefix("!wait ") {
            follow(&mut panel, Duration::from_secs(secs.trim().parse().unwrap()), false);
        } else if let Some(model) = line.strip_prefix("!enter") {
            // The picker is a window of its own over the chat: Enter through its steps, as the loop does.
            match aether.launch_selection() {
                Some(view) => {
                    let id = view.id.clone();
                    let mut picker = crate::tui::provider::Picker::for_launch(view);
                    let chosen = (0..6).find_map(|_| picker.launch_enter());
                    match chosen {
                        Some(chosen) => {
                            let model = Some(model.trim()).filter(|m| !m.is_empty()).unwrap_or(&chosen.model).to_owned();
                            note = format!("picker: {:?} {model:?}", chosen.program);
                            let rest = chosen.rest.as_ref().map(|(effort, profile)| (effort.as_str(), profile.as_str()));
                            panel.choose_launch(&id, chosen.program.as_deref(), &model, rest);
                        }
                        None => note = "the picker chose nothing".into(),
                    }
                }
                None => note = "no picker is open".into(),
            }
            follow(&mut panel, Duration::from_secs(20), true);
            follow(&mut panel, Duration::from_millis(600), false);
        } else if line == "!open" {
            screen(&panel, w, h);
            panel.toggle_activity();
        } else {
            let line = if line == "!approve-launch" {
                assert_eq!(engine, "opencode", "automatic launch checks are restricted to OpenCode");
                let approval = aether.launch_approval().expect("no launch card to confirm");
                let AetherEvent::Confirm { danger, parts, .. } = approval.card else { panic!("not a confirmation") };
                assert!(panel.asking() && danger.is_empty() && !parts.iter().any(|p| p.label.contains("también lanzo")));
                let action = &parts[0];
                assert_eq!(action.kind, crate::aether::PartKind::Action);
                assert_eq!(action.text.lines().next(), Some("Crear un worktree aislado y lanzar OpenCode"));
                assert!(action.text.lines().any(|s| s.strip_prefix("Modelo: ") == Some(model.as_str())));
                let base = format!(" de {};", cwd.display());
                assert!(action.text.lines().any(|s| s.starts_with("Base: commit ") && s.contains(&base)));
                "sí"
            } else { line.as_str() };
            match line.strip_prefix('/') {
                Some(command) => panel.run_command(command),
                None => note = format!("{:?}", panel.submit_input(line, None)),
            }
            if !follow(&mut panel, Duration::from_secs(300), true) { note.push_str(" · the turn did not end in 300 s"); }
            follow(&mut panel, Duration::from_millis(600), false);
        }
        let shown = format!("> {line}\n[{:.1} s] {note}\nnote: {:?}\n\n{}", start.elapsed().as_secs_f32(), panel.note(), screen(&panel, w, h));
        println!("===== {:02} {line} · {:.1} s {note}", n + 1, start.elapsed().as_secs_f32());
        std::fs::write(out.join(format!("{:02}.txt", n + 1)), shown).unwrap();
        // The TUI receives tool events through its console queue, not the background sink.
        let mut tools = Vec::new();
        for entry in panel.log().entries() {
            match entry {
                crate::tui::chat::Entry::User(_) => tools.clear(),
                crate::tui::chat::Entry::Tool { tool, ok, times, .. } =>
                    tools.push(serde_json::json!({"tool":tool, "ok":ok, "times":times})),
                _ => {}
            }
        }
        let trace = serde_json::json!({
            "engine":engine, "configuredModel":model, "modelSequence":panel.model_sequence(),
            "lastTurn":aether.latency(), "tools":tools
        });
        std::fs::write(out.join(format!("{:02}-trace.json", n + 1)), trace.to_string()).unwrap();
        for agent in terminals.client.list().unwrap_or_default() {
            let rows = terminals.client.screen(&agent.id).unwrap_or_default().join("\n");
            std::fs::write(out.join(format!("{:02}-{}-{}.txt", n + 1, agent.program, agent.id)), rows).unwrap();
        }
    }
    let turns: Vec<serde_json::Value> = aether.history().into_iter()
        .map(|t| serde_json::json!({"role": t.role, "text": t.text})).collect();
    std::fs::write(out.join("turns.json"), serde_json::to_string_pretty(&turns).unwrap()).unwrap();
    for s in crate::assistant::actions::Terminals::list(&*terminals).unwrap_or_default() { let _ = crate::assistant::actions::Terminals::kill(&*terminals, &s.id); }
    let _ = terminals.client.shutdown_host();
    headless.stop();
    let _ = std::fs::remove_dir_all(&scratch);
}
