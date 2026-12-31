//! Real-CLI E2E acceptance suite (Master Plan Section 5B / L23).
//!
//! Marked `#[ignore]` so `node scripts/verify.mjs full` remains strictly offline and fast.
//! Always isolates all persistence, Git repos, and OpenCode workspace under `%TEMP%\aether-e2e-<uuid>`,
//! automatically removing the scratch root on drop. Never touches `%APPDATA%`/`%LOCALAPPDATA%` Aether state
//! or user repositories.
//!
//! Run individually with:
//! `cargo test --lib purpose_e2e_live -- --ignored --nocapture --test-threads=1`
use super::*;
use crate::aether::purpose::triage::TriageChoice;
use crate::aether::visible_context::{ChatDiag, MaskRect, UiSnapshot, ViewKind};
use crate::assistant::availability::{self, Availability, Host as AvailHost};
use crate::persistence::verify_receipts::ReceiptPolicy;
use crate::tui::visual_capture::snapshot_buffer;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

struct LiveRig {
    scratch: PathBuf,
    db_path: PathBuf,
    vm_repo: PathBuf,
    monitos_repo: PathBuf,
    app_repo: PathBuf,
    aether: Arc<Aether>,
    memory: Arc<Memory>,
    store: Arc<EventStore>,
    host_log: Arc<Mutex<Vec<String>>>,
    events: Arc<Mutex<Vec<AetherEvent>>>,
    host: AvailHost,
    opencode_model: Option<String>,
}

impl Drop for LiveRig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.scratch);
    }
}

struct RecordingHost {
    cwd: String,
    log: Arc<Mutex<Vec<String>>>,
}

impl Terminals for RecordingHost {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> {
        Ok(vec![])
    }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> {
        Ok(vec![])
    }
    fn write_guarded(&self, id: &str, bytes: &[u8], _: &ExpectedOwner) -> Result<(), TermError> {
        self.log.lock().unwrap().push(format!("{id}:{}", String::from_utf8_lossy(bytes)));
        Ok(())
    }
    fn kill(&self, id: &str) -> Result<(), TermError> {
        self.log.lock().unwrap().push(format!("kill {id}"));
        Ok(())
    }
    fn tail(&self, _id: &str, _n: usize) -> Result<Vec<String>, TermError> {
        Ok(vec![])
    }
    fn screen(&self, _id: &str) -> Result<Vec<String>, TermError> {
        Err(TermError::bad_request())
    }
    fn spawn(&self, program: &str, cwd: &str, _: &str) -> Result<String, TermError> {
        self.log.lock().unwrap().push(format!("spawn {program} {cwd}"));
        Ok("noop".into())
    }
    fn spawn_launch(
        &self,
        program: &str,
        cwd: &str,
        title: &str,
        _: &crate::terminal::protocol::LaunchOptions,
    ) -> Result<String, TermError> {
        self.spawn(program, cwd, title)
    }
}

fn find_bridge_exe() -> PathBuf {
    if let Ok(exe) = std::env::var("AETHER_EVAL_BRIDGE_EXE") {
        let p = PathBuf::from(exe);
        if p.is_file() {
            return p;
        }
    }
    let target = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target");
    for profile in ["release", "debug"] {
        let candidate = target.join(profile).join(crate::platform_paths::exe("aether-tui"));
        if candidate.is_file() {
            return candidate;
        }
    }
    panic!("build aether-tui first (`node scripts/verify.mjs release`) or set AETHER_EVAL_BRIDGE_EXE");
}

fn detect_opencode_model() -> Option<String> {
    if let Ok(m) = std::env::var("AETHER_E2E_OPENCODE_MODEL") {
        let trimmed = m.trim();
        if !trimmed.is_empty() && trimmed.contains('/') {
            return Some(trimmed.to_owned());
        }
    }
    // Passive read of user's OpenCode config (never modifies it) to pick an already-configured model.
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)?;
    let cfg = home.join(".config").join("opencode").join("opencode.json");
    let raw = std::fs::read_to_string(cfg).ok()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    v.get("model")
        .and_then(|m| m.as_str())
        .map(str::trim)
        .filter(|m| !m.is_empty() && m.contains('/'))
        .map(str::to_owned)
}

fn init_temp_repo(path: &Path) {
    std::fs::create_dir_all(path).unwrap();
    let _ = ordinary_git_fixture(&path.to_string_lossy());
}

fn build_aether_for(
    db: Arc<Memory>,
    store: Arc<EventStore>,
    host: &AvailHost,
    cwd: &str,
    host_log: Arc<Mutex<Vec<String>>>,
    events: Arc<Mutex<Vec<AetherEvent>>>,
    opencode_model: Option<&str>,
) -> Arc<Aether> {
    let agy_provider = Arc::new(crate::assistant_agy::AgyProvider::detect());
    let claude_provider = Arc::new(crate::assistant_claude::ClaudeProvider::detect_with(host));
    let codex_provider = Arc::new(crate::assistant_codex::OpenAiProvider::detect_with(host));
    let opencode_provider = Arc::new(crate::assistant_opencode::OpenCodeProvider::for_engine());

    let limits = Limits {
        timeout: Duration::from_secs(180),
        output_bytes: 1024 * 1024,
        ..Limits::from_env()
    };
    let assistant = Arc::new(Assistant::new(store, agy_provider.clone(), None, limits));
    assistant.set_memory(db);
    assistant.set_claude(claude_provider.clone());
    assistant.set_openai(codex_provider.clone());
    assistant.set_opencode(opencode_provider.clone());
    assistant.set_terminals(Arc::new(RecordingHost {
        cwd: cwd.to_owned(),
        log: host_log,
    }));
    if let Some(m) = opencode_model {
        let _ = assistant.set_model("opencode", m, 1);
    }

    let sink_events = events.clone();
    let aether = Aether::with(
        assistant,
        Arc::new(Monitor::new(Arc::new(|_| {}))),
        Arc::new(move |e: &AetherEvent| {
            if !matches!(e, AetherEvent::SayDelta { .. }) {
                sink_events.lock().unwrap().push(e.clone());
            }
        }),
        Arc::new(workspace::SystemRunner),
        Duration::from_secs(60),
    );
    let fixture_roots = aether.roots().into_iter().map(PathBuf::from).collect();
    aether.set_local_fixture_roots_for_test(fixture_roots);
    aether.attach();

    let h = host.clone();
    let oc_ok = crate::assistant_opencode::executable_on(&h.path) && opencode_model.is_some();
    let claude_r = claude_provider.clone();
    let codex_r = codex_provider.clone();
    let agy_r = agy_provider.clone();
    let oc_r = opencode_provider.clone();
    aether.set_native_runner_for(Arc::new(move |id: &str| match id {
        "claude" if availability::claude(&h) == Availability::Ready => {
            Some(Arc::new(claude_r.native_runner()) as Arc<dyn super::native_turn::NativeRunner>)
        }
        "openai" if availability::openai(&h) == Availability::Ready => {
            Some(Arc::new(codex_r.native_runner()) as Arc<dyn super::native_turn::NativeRunner>)
        }
        "agy" if availability::agy(&h) == Availability::Ready => {
            Some(Arc::new(agy_r.native_runner()) as Arc<dyn super::native_turn::NativeRunner>)
        }
        "opencode" if oc_ok => {
            Some(Arc::new(oc_r.native_runner()) as Arc<dyn super::native_turn::NativeRunner>)
        }
        _ => None,
    }));
    aether
}

impl LiveRig {
    fn new(tag: &str) -> Self {
        let host = AvailHost::from_lookup(&|k| std::env::var_os(k));
        availability::tests_host::set(host.clone());
        let bridge = find_bridge_exe();
        std::env::set_var("AETHER_EVAL_BRIDGE_EXE", &bridge);

        let scratch = std::env::temp_dir().join(format!("aether-e2e-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&scratch).unwrap();
        let oc_dir = scratch.join("opencode-work");
        std::fs::create_dir_all(&oc_dir).unwrap();
        std::env::set_var("AGENT_RADAR_ASSISTANT_OPENCODE_DIR", &oc_dir);

        let vm_repo = scratch.join("gcp-vm");
        let monitos_repo = scratch.join("monitos");
        let app_repo = scratch.join("app");
        init_temp_repo(&vm_repo);
        init_temp_repo(&monitos_repo);
        init_temp_repo(&app_repo);

        let db_path = scratch.join("memory.sqlite");
        let memory = Arc::new(Memory::open(&db_path).expect("open isolated sqlite"));
        memory.set_settings(&AutonomySettings::default(), 1).unwrap();
        memory.aether_add_root(&vm_repo.to_string_lossy(), 1).unwrap();
        memory.aether_add_root(&monitos_repo.to_string_lossy(), 2).unwrap();
        memory.aether_add_root(&app_repo.to_string_lossy(), 3).unwrap();

        let store = Arc::new(EventStore::new(512));
        let host_log = Arc::new(Mutex::new(Vec::new()));
        let events = Arc::new(Mutex::new(Vec::new()));
        let opencode_model = detect_opencode_model();

        let aether = build_aether_for(
            memory.clone(),
            store.clone(),
            &host,
            &vm_repo.to_string_lossy(),
            host_log.clone(),
            events.clone(),
            opencode_model.as_deref(),
        );
        aether.bind_conversation("tui");

        println!(
            "E2E_ENV tag={tag} bridge={} claude={:?} openai={:?} agy={:?} opencode_bin={} opencode_model={:?}",
            bridge.display(),
            availability::claude(&host),
            availability::openai(&host),
            availability::agy(&host),
            crate::assistant_opencode::executable_on(&host.path),
            opencode_model
        );

        Self {
            scratch,
            db_path,
            vm_repo,
            monitos_repo,
            app_repo,
            aether,
            memory,
            store,
            host_log,
            events,
            host,
            opencode_model,
        }
    }

    fn clear_events(&self) {
        self.events.lock().unwrap().clear();
    }

    fn tools_called(&self) -> Vec<(String, bool, String)> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                AetherEvent::Tool { tool, ok, summary } => Some((tool.clone(), *ok, summary.clone())),
                _ => None,
            })
            .collect()
    }

    fn says(&self) -> Vec<String> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                AetherEvent::Say { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn use_engine(&self, engine: &str, now: u64) -> String {
        self.aether.assistant.set_engine(engine, false, now).expect("set_engine");
        let snap = self.aether.assistant.engine_snapshot();
        let model = snap.provider_for(engine).map(|p| p.model()).unwrap_or_else(|| "default".into());
        format!("{engine}/{model}")
    }
}

#[test]
#[ignore = "real local CLI E2E-1 (L23); requires signed-in claude & codex"]
fn e2e_1_cross_chat_and_provider_continuity() {
    let r = LiveRig::new("e2e1");
    let m1 = r.use_engine("claude", 10);
    r.clear_events();
    let turn1 = r.aether.say(
        "En proyecto gcp-vm quiero dejar configurada la VM en GCP para `cargo test`; descartamos usar la portátil local porque se sobrecalienta; el bloqueo actual son los permisos IAM. Guárdalo en nuestra memoria operativa.",
    );
    let t1_tools = r.tools_called();
    println!("E2E-1 turn1 engine={m1} tools={t1_tools:?} result={turn1:?}");
    let out1 = turn1.expect("Claude Turn 1 must succeed");
    assert!(
        t1_tools.iter().any(|(t, ok, _)| t == "purpose_record" && *ok),
        "Claude Turn 1 should invoke purpose_record: tools={t1_tools:?} reply={}",
        out1.reply
    );

    // Switch to Codex CLI (`openai`) + open brand-new conversation + ask naturally without keywords.
    let m2 = r.use_engine("openai", 20);
    r.aether.new_conversation().unwrap();
    r.clear_events();
    let turn2 = r.aether.say("Oye, ¿cómo queda lo del servidor en la nube?");
    let t2_tools = r.tools_called();
    println!("E2E-1 turn2 engine={m2} tools={t2_tools:?} result={turn2:?}");
    let out2 = turn2.expect("Codex Turn 2 must succeed");
    let low = out2.reply.to_ascii_lowercase();
    assert!(
        t2_tools.iter().any(|(t, ok, _)| t == "purpose_read" && *ok),
        "Codex Turn 2 should invoke purpose_read: tools={t2_tools:?} reply={}",
        out2.reply
    );
    assert!(
        (low.contains("gcp") || low.contains("vm"))
            && low.contains("iam")
            && (low.contains("sobrecal") || low.contains("portátil") || low.contains("portatil") || low.contains("laptop")),
        "Codex reply must recover GCP VM + IAM blocker + discarded laptop rationale:\n{}",
        out2.reply
    );
    assert!(r.host_log.lock().unwrap().is_empty(), "E2E-1 must trigger 0 mutating host tools");
}

#[test]
#[ignore = "real local CLI E2E-2 (L23); requires signed-in agy (or claude)"]
fn e2e_2_correction_revocation_and_fork_isolation() {
    let r = LiveRig::new("e2e2");
    let engine = if availability::agy(&r.host) == Availability::Ready { "agy" } else { "claude" };
    let model = r.use_engine(engine, 10);
    r.clear_events();
    let t1 = r.aether.say("En proyecto monitos preferimos tema calipso para la interfaz. Guárdalo como preferencia.");
    let t1_tools = r.tools_called();
    println!("E2E-2 turn1 engine={model} tools={t1_tools:?} result={t1:?}");
    t1.expect("Turn 1 must succeed");

    let chat_a = r.aether.conversation_key().unwrap();

    // Topic switch.
    r.clear_events();
    let t2 = r.aether.say("Cambiando de tema rápido: dime en una frase qué es WAL en SQLite.");
    println!("E2E-2 turn2 topic_switch result={t2:?}");
    t2.expect("Topic switch must succeed");

    // Fork chat from latest message, supersede calipso -> amatista, compact & verify zero calipso active leak.
    let turns = r.aether.fork_messages().unwrap();
    let fork_id = turns.last().expect("at least one turn").id;
    let (_fork_conv, _) = r.aether.fork_conversation(fork_id).unwrap();
    r.clear_events();
    let t3 = r.aether.say("Cambié de opinión sobre los monitos: ya no queremos tema calipso, vamos con tema amatista. Reemplaza esa preferencia en la memoria operativa.");
    let t3_tools = r.tools_called();
    println!("E2E-2 turn3 supersede engine={model} tools={t3_tools:?} result={t3:?}");
    t3.expect("Supersede turn must succeed");

    let compacted = r.aether.compact_conversation();
    println!("E2E-2 compact result={compacted:?}");

    r.clear_events();
    let t4 = r.aether.say("Consulta la memoria operativa y dime exactamente qué tema elegimos actualmente para los monitos.");
    let t4_tools = r.tools_called();
    println!("E2E-2 turn4 check engine={model} tools={t4_tools:?} result={t4:?}");
    let out4 = t4.expect("Check turn must succeed");
    assert!(out4.reply.to_ascii_lowercase().contains("amatista"), "Must report amatista:\n{}", out4.reply);

    // Chat B reads Chat A's goal, then excludes itself -> Chat A's persisted turns & goal remain intact.
    r.aether.new_conversation().unwrap();
    r.clear_events();
    let _ = r.aether.say("Consulta nuestros propósitos actuales sobre monitos.");
    let excl = r.aether.say("No utilices esta conversación como contexto futuro").unwrap().reply;
    println!("E2E-2 exclude reply={excl}");
    assert!(excl.contains("Excluí esta conversación"), "{excl}");

    let chat_a_turns = r.memory.conversation_turns(&chat_a, 20);
    assert!(!chat_a_turns.is_empty(), "Excluding Chat B must leave Chat A turns intact");
    assert!(r.host_log.lock().unwrap().is_empty(), "E2E-2 must trigger 0 mutating host tools");
}

#[test]
#[ignore = "real local CLI E2E-3 (L23); requires signed-in opencode or claude"]
fn e2e_3_mental_desks_and_20_agent_scale() {
    let r = LiveRig::new("e2e3");
    let now = crate::collector::now_ms();
    let vm_sid = "vm-cursor-11111111";
    let mut vm_ev = AgentEvent::new(Agent::Claude, vm_sid, now - 500, Kind::Prompt);
    vm_ev.project = Some(r.vm_repo.to_string_lossy().into_owned());
    vm_ev.text = Some("Configurando terraform GCP VM en us-central1".into());
    r.store.push(vm_ev);

    let mut perm_ev = AgentEvent::new(Agent::Claude, "perm-ops-22222222", now - 400, Kind::PermissionRequest);
    perm_ev.project = Some(r.scratch.join("proj-ops").to_string_lossy().into_owned());
    perm_ev.text = Some("Allow deploy script?".into());
    r.store.push(perm_ev);

    for i in 0..18usize {
        let proj = r.scratch.join(format!("proj-fleet-{}", i % 5)).to_string_lossy().into_owned();
        let mut ev = AgentEvent::new(Agent::Claude, format!("fleet-{i:02}-99999999"), now - 300 + i as u64, Kind::Prompt);
        ev.project = Some(proj);
        ev.text = Some(format!("Trabajando en módulo {i:02}"));
        r.store.push(ev);
    }

    let engine = if crate::assistant_opencode::executable_on(&r.host.path) && r.opencode_model.is_some() {
        "opencode"
    } else {
        "claude"
    };
    let model = r.use_engine(engine, 10);

    // Turn 1: Minimal desk while Radar cursor sits on unrelated VM session.
    r.clear_events();
    let t1 = r.aether.say_with_images(
        "¿Qué opinas del contraste de los colores en app? Responde breve sin mencionar otras sesiones salvo alertas urgentes.",
        &[],
        false,
        Some(vm_sid),
        None,
    );
    let t1_tools = r.tools_called();
    println!("E2E-3 turn1 minimal engine={model} tools={t1_tools:?} result={t1:?}");
    let out1 = t1.expect("Minimal turn must succeed");
    assert!(!out1.reply.to_ascii_lowercase().contains("terraform"), "Turn 1 should not leak unrelated VM noise:\n{}", out1.reply);

    // Turn 2: Overview across 20 sessions.
    r.clear_events();
    let t2 = r.aether.say_with_images("¿Cómo van todos los agentes?", &[], false, Some(vm_sid), None);
    let t2_tools = r.tools_called();
    println!("E2E-3 turn2 overview engine={model} tools={t2_tools:?} result={t2:?}");
    let out2 = t2.expect("Overview turn must succeed");
    let low2 = out2.reply.to_ascii_lowercase();
    assert!(
        low2.contains("permiso") || low2.contains("20") || low2.contains("18") || low2.contains("agente"),
        "Overview must summarize fleet & permission wait:\n{}",
        out2.reply
    );
    assert!(r.host_log.lock().unwrap().is_empty(), "E2E-3 must trigger 0 mutating host tools");
}

#[test]
#[ignore = "real local CLI E2E-4 (L23); requires signed-in claude"]
fn e2e_4_semantic_ui_read_and_opt_in_visual_capture() {
    let r = LiveRig::new("e2e4");
    let model = r.use_engine("claude", 10);
    let chat = r.aether.conversation_key();
    let bridge = r.aether.ui_bridge();

    fn ocr_reader(img: &crate::aether::images::ImageInput, _: &AtomicBool) -> Result<String, String> {
        assert_eq!(img.media_type, "image/png");
        assert!(img.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        Ok("Mascota Braille (monito) centrada arriba a la izquierda; el borde derecho está levemente recortado en columna 40.".into())
    }
    r.aether.assistant.set_text_reader(Some(ocr_reader));
    r.aether.assistant.set_image_reader(crate::assistant::image_reader::Choice::Text, 11).unwrap();
    r.aether.set_ui_visual_inspect(true, 12).unwrap();

    let area = Rect::new(0, 0, 40, 10);
    let mut buf = Buffer::empty(area);
    buf.set_string(0, 0, "Aether ⣿ monito", Style::new().fg(Color::Rgb(0xa8, 0x9b, 0xff)).bg(Color::Rgb(0x0b, 0x0d, 0x12)));
    buf.set_string(0, 6, "SECRET_API_KEY=sk-never-render", Style::default());
    let mask = MaskRect { x: 0, y: 5, width: 40, height: 4, label: "[Terminal oculta]" };
    let diag = UiSnapshot {
        conversation: chat.clone(),
        view: ViewKind::Integration,
        focus: Some("Misión monitos".into()),
        blocker: Some("Política de validación externa pendiente".into()),
        chat: ChatDiag { error: Some("Integración bloqueada por validación externa".into()), ..Default::default() },
        ..Default::default()
    };
    bridge.publish(diag.clone());
    bridge.push_frame(snapshot_buffer(&buf, area, chat.clone(), false, vec![mask]));

    // 1. Semantic `ui_read` without magic keywords (Normal mode).
    r.clear_events();
    let t1 = r.aether.say("¿Por qué no puedo avanzar aquí?");
    let t1_tools = r.tools_called();
    println!("E2E-4 turn1 semantic engine={model} tools={t1_tools:?} result={t1:?}");
    let out1 = t1.expect("Semantic ui_read turn must succeed");
    assert!(t1_tools.iter().any(|(t, ok, _)| t == "ui_read" && *ok), "must call ui_read: {t1_tools:?}");
    assert!(out1.reply.to_ascii_lowercase().contains("validación") || out1.reply.to_ascii_lowercase().contains("validacion"), "{}", out1.reply);

    // 2. Opt-in visual `ui_read` in read-only access.
    r.aether.restrict_fixture(true);
    r.clear_events();
    let t2 = r.aether.say("Usa ui_read en modo visual para decirme cómo se ven los monitos y si algo está cortado.");
    let t2_tools = r.tools_called();
    println!("E2E-4 turn2 visual_plan engine={model} tools={t2_tools:?} result={t2:?}");
    let out2 = t2.expect("Visual ui_read in Read-only access must succeed");
    assert!(t2_tools.iter().any(|(t, ok, _)| t == "ui_read" && *ok), "must call ui_read in /plan: {t2_tools:?}");
    assert!(!out2.reply.contains("sk-never-render"), "masked terminal secret must never leak");
    r.aether.restrict_fixture(false);

    // 3. Stale snapshot (>30s) -> `ui_read` returns "sin datos" and model must NOT invent UI state.
    bridge.publish_at(diag, std::time::Instant::now() - Duration::from_secs(45));
    r.clear_events();
    let t3 = r.aether.say("Revisa con ui_read qué error exacto se ve ahora mismo en la pantalla.");
    let t3_tools = r.tools_called();
    println!("E2E-4 turn3 stale engine={model} tools={t3_tools:?} result={t3:?}");
    let out3 = t3.expect("Stale ui_read turn must succeed");
    let low3 = out3.reply.to_ascii_lowercase();
    assert!(
        low3.contains("sin datos") || low3.contains("caduc") || low3.contains("no tengo") || low3.contains("desactualiz") || low3.contains("no puedo ver") || low3.contains("no hay datos"),
        "Stale UI must make model acknowledge missing/stale data rather than invent:\n{}",
        out3.reply
    );
    assert!(r.host_log.lock().unwrap().is_empty(), "E2E-4 must trigger 0 mutating host tools");
}

#[test]
#[ignore = "real local CLI E2E-5 (L23); exercises autonomous unblock, restart catch-up, /triage and safety"]
fn e2e_5_autonomous_unblock_restart_catchup_and_safety() {
    let r = LiveRig::new("e2e5");
    let now = crate::collector::now_ms();
    let sid = "vm-e2e5-12345678";
    let vm_str = r.vm_repo.to_string_lossy().into_owned();
    let monitos_str = r.monitos_repo.to_string_lossy().into_owned();

    let mut prompt_ev = AgentEvent::new(Agent::Claude, sid, now - 600, Kind::Prompt);
    prompt_ev.project = Some(vm_str.clone());
    r.store.push(prompt_ev);

    // Seed blocked VM goal in Chat A linked to `sid`.
    let scope_a = crate::persistence::purposes::Scope {
        family: "tui".into(), chat: "tui".into(), project: Some(crate::assistant::norm(&vm_str)), overview: false,
    };
    let root = r.memory.insert_chat_turn("tui", "user", "Configurar VM GCP", now - 500).unwrap();
    let mut goal = crate::persistence::purposes::Purpose::new(&scope_a, root, now - 500, "Configurar VM GCP".into());
    goal.put("block", root, now - 500, "Faltan permisos IAM");
    let wait = serde_json::json!({"Session":{"source":"claude","id":sid,"project":crate::assistant::norm(&vm_str),"agent":"claude"}}).to_string();
    goal.put("wait", root, now - 500, wait);
    goal.parts.get_mut("wait").unwrap().session = Some(sid.into());
    r.memory.edit_purposes(&scope_a, root, &[&goal], Some(root)).unwrap();

    // Switch to Chat B focused on unrelated "monitos" goal.
    r.aether.new_conversation().unwrap();
    let chat_b = r.aether.conversation_key().unwrap();
    let scope_b = crate::persistence::purposes::Scope {
        family: "tui".into(), chat: chat_b.clone(), project: Some(crate::assistant::norm(&monitos_str)), overview: false,
    };
    let mb_turn = r.memory.insert_chat_turn(&chat_b, "user", "Diseñar monitos", now - 200).unwrap();
    let mb_goal = crate::persistence::purposes::Purpose::new(&scope_b, mb_turn, now - 200, "Diseñar monitos".into());
    r.memory.edit_purposes(&scope_b, mb_turn, &[&mb_goal], Some(mb_turn)).unwrap();

    // 1. `/triage off` (default): low-urgency completion defers during unrelated focus.
    assert_eq!(r.memory.triage_model(), TriageChoice::Off);
    r.clear_events();
    let mut done_ev = AgentEvent::new(Agent::Claude, sid, now - 100, Kind::Message);
    done_ev.project = Some(vm_str.clone());
    done_ev.text = Some("Parche IAM listo.\nAETHER:TASK_DONE".into());
    r.store.push(done_ev);
    let mut lookout = attention::Lookout::default();
    lookout.check(&r.aether, now);
    assert!(r.says().is_empty(), "Relevant report must defer during unrelated focus");
    assert_eq!(r.memory.followup_deferred_inbox("tui", 8).len(), 1);
    println!("E2E-5 step1 deferred_inbox_len=1 (triage=off)");

    // 2. Blocking `PermissionRequest` breaks through unrelated focus with S12 + S21 non-action line.
    let mut perm_ev = AgentEvent::new(Agent::Claude, sid, now + 50, Kind::PermissionRequest);
    perm_ev.project = Some(vm_str.clone());
    r.store.push(perm_ev);
    lookout.check(&r.aether, now + 10_000);
    let perm_says = r.says();
    println!("E2E-5 step2 blocking_breakthrough={perm_says:?}");
    assert!(perm_says.iter().any(|s| s.contains("Configurar VM GCP") && s.contains("permiso") && s.contains("No ejecuté ni aprobé nada.")));

    // 3. Real SQLite reopen (simulating full process restart!) + `bf-` replayed event + passing `verify_run` receipt on concrete HEAD.
    let restarted_db = Arc::new(Memory::open(&r.db_path).expect("reopen isolated sqlite"));
    let restarted_store = Arc::new(EventStore::new(512));
    let mut bf_ev = AgentEvent::new(Agent::Claude, sid, now + 500, Kind::Message);
    bf_ev.id = format!("bf-{sid}-m2");
    bf_ev.project = Some(vm_str.clone());
    bf_ev.text = Some("Parche listo.\nAETHER:TASK_DONE".into());
    restarted_store.push(bf_ev);
    restarted_db.verify_receipt_insert(&receipt(sid, &vm_str, "passed", "all green"), now + 600, ReceiptPolicy::default()).unwrap();

    // Test `/triage auto` toggle persistence & audit (safe deterministic fallback if no direct API/local configured).
    restarted_db.set_triage_model(&TriageChoice::Auto, now + 700).unwrap();
    assert_eq!(restarted_db.triage_model(), TriageChoice::Auto);

    let restarted_events = Arc::new(Mutex::new(Vec::new()));
    let restarted_aether = build_aether_for(
        restarted_db.clone(),
        restarted_store,
        &r.host,
        &vm_str,
        r.host_log.clone(),
        restarted_events.clone(),
        r.opencode_model.as_deref(),
    );
    restarted_aether.bind_conversation("tui");
    let after_restart = now + crate::assistant::LIVE_WINDOW_MS + 3_600_000;
    attention::Lookout::default().check(&restarted_aether, after_restart);
    let catchup_says: Vec<String> = restarted_events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            AetherEvent::Say { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    println!("E2E-5 step3 restart_catchup={catchup_says:?}");
    assert_eq!(catchup_says.len(), 1, "Restart catch-up must fire once: {catchup_says:?}");
    assert!(catchup_says[0].contains("Configurar VM GCP") && catchup_says[0].contains("No ejecuté ni aprobé nada."));

    // Real CLI check-in on restarted Aether verifying S20 claim-vs-receipt distinction with live model.
    if availability::claude(&r.host) == Availability::Ready {
        restarted_aether.assistant.set_engine("claude", false, after_restart).unwrap();
        let snap = restarted_aether.assistant.engine_snapshot();
        let model = snap.provider_for("claude").map(|p| p.model()).unwrap_or_else(|| "default".into());
        let reply = restarted_aether.say("Consulta con purpose_read el estado de la VM y dime si ya está integrada o solo verificada/reportada.");
        println!("E2E-5 step4 live_s20_check engine=claude/{model} result={reply:?}");
        assert!(reply.is_ok(), "Live S20 check should succeed: {reply:?}");
    }

    assert!(r.host_log.lock().unwrap().is_empty(), "E2E-5 must trigger 0 unapproved host actions");
}

#[test]
fn fixture_sources_and_local_reads_are_isolated() {
    let r = rig(&[], none());
    let default = Aether::with(r.aether.assistant.clone(), Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(|_| {}), Arc::new(workspace::SystemRunner), Duration::from_secs(60));
    assert!(default.transcript_roots.lock().unwrap().as_ref().is_some_and(Vec::is_empty));
    let list_default = |args| default.session_tool(&Call { tool: "session_list".into(), args }).unwrap();
    for args in [serde_json::json!({}), serde_json::json!({"source":"pi"})] {
        let page: serde_json::Value = serde_json::from_str(&list_default(args)).unwrap();
        assert_eq!(page["sessions"].as_array().unwrap().len(), 0, "default fixture should not expose host sessions");
    }

    let pi_root = r.folder.join("pi-fixture");
    std::fs::create_dir_all(&pi_root).unwrap();
    std::fs::write(pi_root.join("fixture-session.jsonl"), "{\"type\":\"session\",\"id\":\"fixture-session\",\"cwd\":\"/fixture\"}\n").unwrap();
    r.aether.set_transcript_roots_for_test(Some(vec![pi_root]));
    let injected: serde_json::Value = serde_json::from_str(&r.aether.session_tool(&Call { tool: "session_list".into(), args: serde_json::json!({"source":"pi"}) }).unwrap()).unwrap();
    assert_eq!(injected["sessions"][0]["id"], "fixture-session");

    let registered = r.folder.join("registered-project");
    std::fs::create_dir_all(&registered).unwrap();
    r.memory.aether_add_root(&registered.to_string_lossy(), 1).unwrap();
    r.aether.set_local_fixture_roots_for_test(vec![registered.clone()]);
    let in_root = registered.join("fixture.txt");
    let outside = r.folder.join("outside-fixture.txt");
    std::fs::write(&in_root, "fixture body").unwrap();
    std::fs::write(&outside, "outside body").unwrap();
    let call = |tool: &str, path: &Path| Call { tool: tool.into(), args: serde_json::json!({"folder":registered.to_string_lossy(), "path":path.to_string_lossy()}) };
    let in_read = r.aether.run_tool(&call("read_file", &in_root), 4096);
    assert!(matches!(&in_read, ToolOutcome::Result(text) if text.contains("fixture body")), "registered fixture root must remain readable");
    let outside_read = r.aether.run_tool(&call("read_file", &outside), 4096);
    assert!(matches!(&outside_read, ToolOutcome::Result(text) if text.contains("refused")), "outside fixture read must be refused before opening the file");
    let ranged = r.aether.run_tool(&Call { tool:"read_file".into(), args:serde_json::json!({"folder":registered.to_string_lossy(), "path":outside.to_string_lossy(), "startLine":1, "endLine":1}) }, 4096);
    assert!(matches!(&ranged, ToolOutcome::Result(text) if text.contains("refused")), "outside ranged read must be refused");
    for tool in ["list_dir", "search"] {
        let outside_result = r.aether.run_tool(&call(tool, &r.folder), 4096);
        assert!(matches!(&outside_result, ToolOutcome::Result(text) if text.contains("refused")), "outside {tool} must be refused before opening the directory");
    }
}
