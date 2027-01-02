//! Design preview (T19a; S26): draws fixed sample scenes of the whole terminal into a `TestBackend` and writes them as one
//! HTML page, so the look (colours, pills, bars, the modal) can be judged in a browser without a console.
//!
//! It is an ignored test, never part of the suite, and writes only where it is told:
//!
//! ```text
//! AETHER_TUI_PREVIEW=<file.html> cargo test --lib tui::preview -- --ignored
//! ```
//!
//! The scenes are sample data (projects, quotas, a conversation), not readings. Every cell becomes a `<span>` with its
//! own foreground, background and weight; a two-cell glyph gets a two-cell box so the columns stay aligned.
use super::chat::Panel;
use super::hud::hud_model;
use super::keys::{Action, Focus, Modal, Pane, State, Win};
use super::provider::Picker;
use super::radar::Coverage;
use super::{chatting, detail_size, inbox, render_board_chat, Board, Mirror};
use crate::aether::AetherEvent;
use crate::model::{Agent, AgentEvent, Kind, Status};
use ratatui::layout::Rect;
use crate::persistence::AetherTurn;
use crate::usage::{PlanUsage, UsageWindow};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;
use std::fmt::Write as _;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

#[cfg(windows)] // drives the Windows-only headless observer
mod live;
mod selectors;

const NOW: u64 = 10_000_000_000;
const MIN: u64 = 60_000;

struct Sample;

impl super::chat::Engine for Sample {
    fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> {
        Ok(())
    }
    fn cancel(&self) {}
}

/// The conversation the sample chat shows (a real chat opens empty).
fn turns() -> Vec<AetherTurn> {
    {
        let turn = |role: &str, text: &str| AetherTurn { id: 0, ts: 0, role: role.into(), text: text.into() };
        vec![
            turn("user", "¿qué está haciendo el subagente de agent-radar?"),
            turn(
                "aether",
                "# Estado del subagente\nEstá **ejecutando los tests** del TUI. El último comando fue `cargo test --lib tui::`:\n\n```rust\n// el resultado del último run\nfn main() {\n    let passed = 388;\n    println!(\"{passed} passed\");\n}\n```\n\n## Qué hizo\n1. Leyó `chat.rs` y `hud.rs`\n2. Cambió **3 archivos**\n   - `theme.rs`\n   - `quota.rs`\n\n### Pendiente\n- 388 tests en verde\n- sin regresiones en el radar\n\n> No ha pedido ningún permiso todavía.",
            ),
            turn("user", "borra la rama vieja"),
        ]
    }
}

/// The answers of a model that marks nothing (2026-12-15: OpenCode's were all grey), drawn in AETHER's own look.
fn unmarked() -> Panel {
    let turn = |role: &str, text: &str| AetherTurn { id: 0, ts: 0, role: role.into(), text: text.into() };
    let (tx, rx) = channel();
    std::mem::forget(tx);
    Panel::new(Arc::new(Sample), rx).seeded(&[
        turn("user", "¿cómo van los dos agentes?"),
        turn("aether", "Los dos siguen trabajando y ninguno te necesita. El del chat va más avanzado: lleva 13 archivos modificados en la rama aether/refinar-el-chat-7fbebc, todavía sin commits.\n\nChat · Claude Code\nHa cambiado la paleta en src/tui/theme.rs y los márgenes en src/tui/layout.rs. Las pruebas de la terminal cerraron con código 0.\n\nRendimiento · Codex\nSigue midiendo antes de tocar nada; su banco de pruebas está en C:\\work\\aether-rendimiento.\n\nMi recomendación: dejarlos terminar y revisar chat.rs al integrar, porque los dos lo tocan."),
        turn("user", "detén los que sobran"),
        turn("aether", "Hecho. Detención global completada: 2 detenidos, 0 omitidos, 0 fallidos.\n- claude · investigar-el-fallo-de-conexion: detenido\n- codex · mejorar-el-rendimiento: detenido"),
    ]).with_memory_state("available")
}

/// An engine whose turn stays open until it is cancelled: the «trabajando» scene needs a running turn.
struct Held {
    gate: Mutex<Receiver<()>>,
    open: Sender<()>,
}

impl super::chat::Engine for Held {
    fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> {
        let _ = self.gate.lock().unwrap().recv();
        Ok(())
    }
    fn cancel(&self) {
        let _ = self.open.send(());
    }
}

/// A chat in the middle of a turn: the question, the tools that already answered and the live row, 12 s in.
fn working(state: &'static str) -> Panel {
    use crate::aether::{console_queue, ConsoleEvent, ConsoleMessage, EngineStep};
    let (open, gate) = channel();
    let (_, rx) = channel();
    let (tx, events) = console_queue::channel();
    let mut panel = Panel::new(Arc::new(Held { gate: Mutex::new(gate), open }), rx).seeded(&turns()[..2]);
    panel.set_console_events(events);
    panel.submit("¿Qué cambió en este proyecto?");
    tx.send(ConsoleMessage::EngineStep(EngineStep::Model(3, 64))).unwrap();
    let send = |event, emitted_at, argument: Option<&str>| {
        let argument = argument.map(str::to_owned);
        tx.send(ConsoleMessage::Event(ConsoleEvent { event, emitted_at, call: argument.clone(), argument, duration_ms: None })).unwrap();
    };
    let mut at = std::time::Instant::now() - std::time::Duration::from_secs(4);
    for (tool, acts_on, ok, ms) in [
        ("list_projects", "", true, 6), ("worktrees_status", "C:/work/aether", true, 1_240), ("read_file", "src/tui/chat.rs", true, 12), ("read_file", "src/tui/theme.rs", true, 9),
        ("search", "«PlanTracker» en aether", false, 320), ("session_read", "claude #a1b2c3 index", true, 140), ("mission_status", "mejorar-chat", true, 9),
    ] {
        send(AetherEvent::ToolStart { tool: tool.into(), summary: acts_on.into() }, at, None);
        at += std::time::Duration::from_millis(ms);
        send(AetherEvent::Tool { tool: tool.into(), ok, summary: String::new() }, at, Some(acts_on).filter(|acts_on| !acts_on.is_empty()));
    }
    send(AetherEvent::State { state }, at, None);
    if state == "investigando" {
        send(AetherEvent::ToolStart { tool: "git".into(), summary: "log en aether".into() }, at, None);
    }
    if state == "pensando" { tx.send(ConsoleMessage::Heard(std::time::Instant::now())).unwrap(); }
    panel.poll();
    panel.set_frame(121);
    std::mem::forget(tx);
    panel.with_memory_state("available").with_model("Claude Opus 5.5")
}

/// The chat right after the launch screen: what the user chose there is starting, a row for each part of it.
fn starting() -> Panel {
    use crate::aether::{console_queue, stages::Stage, ConsoleEvent, ConsoleMessage};
    let (open, gate) = channel();
    let (_, rx) = channel();
    let (tx, events) = console_queue::channel();
    let mut panel = Panel::new(Arc::new(Held { gate: Mutex::new(gate), open }), rx).seeded(&turns()[..2]);
    panel.set_console_events(events);
    panel.submit("deja un agente con el menú");
    let began = std::time::Instant::now() - std::time::Duration::from_secs(4);
    tx.send(ConsoleMessage::Event(ConsoleEvent { event: AetherEvent::State { state: "actuando" }, emitted_at: began, argument: None, call: None, duration_ms: None })).unwrap();
    for (stage, after_ms) in [
        (Stage::Action { tool: "aether_dispatch_mission".into(), acts_on: String::new() }, 0),
        (Stage::Brief, 0), (Stage::Worktree("menu-accesible".into()), 20), (Stage::Terminal("Claude Code".into()), 1_260),
    ] {
        tx.send(ConsoleMessage::Stage { stage, at: began + std::time::Duration::from_millis(after_ms) }).unwrap();
    }
    panel.poll();
    panel.set_frame(41);
    std::mem::forget(tx);
    panel.with_memory_state("available")
}

/// The chat with two agents at work: the card of each one says what it is at.
fn followed() -> Panel {
    use crate::aether::mission_card::{AgentCall, Doing, MissionCard, Phase};
    use crate::aether::{console_queue, ConsoleMessage};
    let (_, rx) = channel();
    let (tx, events) = console_queue::channel();
    let mut panel = Panel::new(Arc::new(Sample), rx).seeded(&turns()[..2]);
    panel.set_console_events(events);
    let now = crate::collector::now_ms();
    for (name, program, model, minutes, subagents, by, tool, on, secs, over) in [
        ("menu-accesible", "Claude Code", "claude-opus-5-5", 6, 2, Some("Explore"), "Grep", "launch_selection", 7, false),
        ("rendimiento-del-chat", "Codex", "gpt-6.3-astra", 21, 0, None, "exec_command", "cargo test --lib tui::chat", 34, true),
    ] {
        let call = AgentCall { by: by.map(str::to_owned), tool: tool.into(), on: Some(on.into()), ts: now - secs * 1_000, over, failed: over };
        let card = MissionCard {
            id: name.into(), hosted: format!("t-{name}"), branch: Some(format!("aether/{name}")), clean: None, name: name.into(), program: program.into(),
            chosen_model: None, chosen_effort: None, chosen_mode: None, observed_model: Some(model.into()), observed_effort: Some("high".into()), phase: Phase::Working,
            started_ms: now - minutes * MIN, age_at_ms: now, subagents: Some(subagents), commits: Some(1), files: Some(4), waiting: false, warning: None,
            doing: Some(Doing::Call(call)),
        };
        tx.send(ConsoleMessage::MissionCard { card, launch: true }).unwrap();
    }
    panel.poll();
    std::mem::forget(tx);
    panel.with_memory_state("available")
}

/// The chat while AETHER does something on the user's desktop.
fn on_the_desktop() -> Panel {
    use crate::aether::pilot::{Mark, Progress, Step, Trail};
    let (_, rx) = channel();
    let step = |what: &str, app: &str, times| Step { what: what.into(), app: app.into(), done: true, times };
    let steps = [step("clic", "Spotify", 2), step("escribe 21 caracteres", "Spotify", 1), step("pulsa enter", "Spotify", 1)];
    let trail = Trail { acts: 7, undone: 0, steps: steps.into() };
    Panel::new(Arc::new(Sample), rx).seeded(&turns()[..2]).with_desktop(Progress { state: Mark::Acting, paused: false, trail }).with_memory_state("available")
}

fn session(agent: Agent, source: Option<&str>, id: &str, kind: Kind, age_ms: u64, project: &str) -> AgentEvent {
    let mut e = AgentEvent::new(agent, id, NOW - age_ms, kind);
    e.source = source.map(str::to_owned);
    e.project = Some(project.to_owned());
    e
}

/// The sample fleet. The rose session (`g`, the one selected first) coordinates child sessions, the Gentle Shell shape
/// of a sub-agent: a scout that is searching, a reviewer between two tools and a writer that ended. The Claude session
/// (`c`) has the other shape, sub-agents that live inside it: an Explore launched by a `Task` whose answer names it, so
/// its brief is linked to it, and a general-purpose one that failed.
fn fleet() -> Vec<AgentEvent> {
    let radar = "C:/work/agent-radar";
    let hack = "C:/work/hackamine2026";
    let with = |mut e: AgentEvent, tool: &str, detail: Option<&str>, call: &str| {
        (e.tool, e.detail, e.call_id) = (Some(tool.into()), detail.map(str::to_owned), Some(call.into()));
        e
    };
    let ended = |mut e: AgentEvent, status: Status| {
        e.status = Some(status);
        e
    };
    // Gentle Shell: `g` and its child sessions.
    let rose = |id: &str, kind: Kind, age: u64| session(Agent::Claude, Some("gentle-shell"), id, kind, age, radar);
    let child = |mut e: AgentEvent, role: &str| {
        e.parent_session_id = Some("g".into());
        e.actor = Some(role.into());
        e
    };
    // A tool call of `g` that started and ended.
    let ran = |from: u64, to: u64, tool: &str, detail: &str, call: &str| [with(rose("g", Kind::ToolStart, from), tool, Some(detail), call), ended(with(rose("g", Kind::ToolEnd, to), tool, None, call), Status::Ok)];
    let mut first = rose("g", Kind::Prompt, 12 * MIN);
    first.model = Some("claude-opus-5-5".into());
    first.effort = Some("high".into());
    let mut said = rose("g", Kind::Message, 10_000);
    said.model = Some("claude-opus-5-5".into());
    said.text = Some(
        "## Baterías de cuota\nRediseñé las baterías con **sub-bloques de un octavo** y un degradado por nivel.\n\n- `quota.rs`: el dibujo de la batería\n- `theme.rs`: la paleta del degradado\n\n```rust\nlet nivel = restante * 8 / 100;\n```\n\n> Los tests del panel siguen en verde."
            .into(),
    );
    let mut scout = child(rose("s1", Kind::Prompt, 2 * MIN + 30_000), "scout");
    scout.model = Some("claude-haiku-5-5".into());
    scout.text = Some("mapear cómo se dibuja el HUD y qué lee de la sesión".into());
    let mut reviewer = child(session(Agent::Codex, Some("gentle-shell"), "s2", Kind::Prompt, 4 * MIN, radar), "review-risk");
    reviewer.model = Some("gpt-5.5".into());
    let mut writer = child(rose("s3", Kind::Prompt, 9 * MIN), "general-purpose");
    writer.text = Some("escribir los tests del panel de cuotas".into());
    // Claude: `c` and the sub-agents that live inside it.
    let claude = |kind: Kind, age: u64| session(Agent::Claude, None, "c", kind, age, hack);
    let by = |mut e: AgentEvent, role: &str, id: &str| {
        (e.actor, e.actor_id) = (Some(role.into()), Some(id.into()));
        e
    };
    let mut launch = with(claude(Kind::ToolStart, 8 * MIN), "Task", None, "t1");
    launch.text = Some(r#"{"description":"puntaje","prompt":"buscar dónde se calcula el puntaje del equipo y qué tests lo cubren"}"#.into());
    let mut launched = ended(with(claude(Kind::ToolEnd, 8 * MIN - 2_000), "Task", None, "t1"), Status::Ok);
    launched.text = Some(r#"{"agentId":"ag1"}"#.into());
    let mut reading = by(with(claude(Kind::ToolStart, 3 * MIN), "Read", Some("C:/work/hackamine2026/src/score.rs"), "r1"), "Explore", "ag1");
    reading.model = Some("claude-haiku-5-5".into());
    let mut reported = claude(Kind::Message, 2 * MIN + 20_000);
    reported.text = Some("Lancé dos subagentes: uno busca el **cálculo del puntaje** y el otro lo corrige. El segundo falló al editar; lo reviso.".into());
    let mut testing = with(claude(Kind::ToolStart, 2 * MIN), "Bash", Some("cargo test --lib score"), "t");
    testing.model = Some("claude-opus-5-5".into());
    let mut events = vec![first];
    events.extend(ran(9 * MIN, 9 * MIN - 20_000, "Bash", "cargo build", "b1"));
    events.extend([
        writer,
        ended(child(rose("s3", Kind::SessionEnd, 3 * MIN), "general-purpose"), Status::Ok),
        reviewer,
        child(session(Agent::Codex, Some("gentle-shell"), "s2", Kind::TurnEnd, 90_000, radar), "review-risk"),
        scout,
        child(with(rose("s1", Kind::ToolStart, 30_000), "Grep", Some("fn bar"), "g1"), "scout"),
    ]);
    events.extend(ran(40_000, 22_000, "Bash", "cargo test --lib tui::", "b2"));
    events.extend(ran(20_000, 19_000, "Edit", "C:/work/agent-radar/src-tauri/src/tui/theme.rs (+40/-12)", "e1"));
    events.extend(ran(18_000, 17_000, "Edit", "C:/work/agent-radar/src-tauri/src/tui/chat.rs (+9/-2)", "e2"));
    events.extend([
        with(rose("g", Kind::ToolStart, 14_000), "Edit", Some("C:/work/agent-radar/src-tauri/src/tui/quota.rs (+120/-80)"), "e3"),
        said,
        claude(Kind::Prompt, 9 * MIN),
        launch,
        with(claude(Kind::SubagentStart, 8 * MIN - 1_000), "Explore", None, "ag1"),
        launched,
        with(claude(Kind::SubagentStart, 7 * MIN), "general-purpose", None, "ag2"),
        by(with(claude(Kind::ToolStart, 6 * MIN + 30_000), "Edit", Some("C:/work/hackamine2026/src/score.rs (+18/-4)"), "x1"), "general-purpose", "ag2"),
        by(ended(with(claude(Kind::ToolEnd, 6 * MIN + 20_000), "Edit", None, "x1"), Status::Error), "general-purpose", "ag2"),
        by(with(claude(Kind::ToolStart, 6 * MIN), "Bash", Some("rg puntaje src"), "r0"), "Explore", "ag1"),
        by(ended(with(claude(Kind::ToolEnd, 6 * MIN - 5_000), "Bash", None, "r0"), Status::Ok), "Explore", "ag1"),
        ended(with(claude(Kind::SubagentEnd, 5 * MIN), "general-purpose", None, "ag2"), Status::Error),
        reading,
        reported,
        testing,
        session(Agent::Codex, None, "x", Kind::PermissionRequest, 3 * MIN, hack),
        session(Agent::Agy, None, "a", Kind::Error, 4 * MIN, "C:/work/voybus"),
        session(Agent::Deepseek, None, "d", Kind::TurnEnd, 50 * MIN, "C:/work/voybus"),
        session(Agent::Opencode, None, "o", Kind::Prompt, 6 * MIN, "C:/work/notes"),
    ]);
    events
}

fn usage() -> Vec<PlanUsage> {
    let w = |label: &str, mins: u64, used: f64, resets: u64| UsageWindow { label: label.into(), used_percent: used, window_mins: Some(mins), resets_at: Some(NOW + resets) };
    vec![
        PlanUsage { agent: Agent::Claude, plan: Some("Max 20x".into()), windows: vec![w("5 hours", 300, 42.4, 125 * MIN), w("Weekly", 10_080, 78.0, 5_000 * MIN)], updated_ms: NOW, source: "t".into() },
        PlanUsage { agent: Agent::Codex, plan: Some("Plus".into()), windows: vec![w("5 hours", 300, 96.5, 42 * MIN), w("Weekly", 10_080, 12.0, 3_000 * MIN)], updated_ms: NOW, source: "t".into() },
    ]
}

fn chat() -> Panel {
    let (tx, rx) = channel();
    let mut panel = Panel::new(Arc::new(Sample), rx).seeded(&turns());
    for event in [
        AetherEvent::Tool { tool: "git branch --merged".into(), ok: true, summary: String::new() },
        AetherEvent::Tool { tool: "read_file".into(), ok: false, summary: String::new() },
        AetherEvent::Confirm { title: "Borrar la rama feat/old".into(), what: "git branch -D feat/old".into(), danger: vec!["no se puede deshacer".into()], parts: vec![], question: String::new(), expires_at: 0 },
    ] {
        tx.send(event).unwrap();
    }
    panel.poll();
    std::mem::forget(tx);
    panel.with_memory_state("available")
}

fn tool_detail() -> Panel {
    struct Editing;
    impl super::chat::Engine for Editing {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { unreachable!() }
        fn cancel(&self) {}
        fn edits_enabled(&self) -> bool { true }
    }
    let (_, plain) = channel();
    let (tx, rx) = crate::aether::console_queue::channel();
    let mut panel = Panel::new(Arc::new(Editing), plain).seeded(&turns());
    panel.set_console_events(rx);
    let start = std::time::Instant::now();
    for (event, emitted_at, argument) in [
        (AetherEvent::ToolStart { tool: "read_file".into(), summary: String::new() }, start, None),
        (AetherEvent::Tool { tool: "read_file".into(), ok: true, summary: String::new() }, start + std::time::Duration::from_millis(37), Some("src/tui/chat.rs".into())),
    ] {
        tx.send(crate::aether::ConsoleMessage::Event(crate::aether::ConsoleEvent { event, emitted_at, argument, call: None, duration_ms: None })).unwrap();
    }
    tx.send(crate::aether::ConsoleMessage::Diff("@@ -8,2 +8,2 @@\n contexto\n-anterior\n+nuevo".into())).unwrap();
    tx.send(crate::aether::ConsoleMessage::Check { header: "cargo check · cwd: C:/demo · salida: 0 · 82 ms".into(), body: "Finished dev profile".into(), truncated: false }).unwrap();
    panel.poll();
    panel.toggle_activity();
    panel.with_memory_state("available")
}

/// A turn of many routine calls, one of them failed, folded into the row of its activity (2026-12-09, «rediseñar el
/// árbol de herramientas del turno»); with `asks`, a turn that stopped at a question nobody has answered yet.
fn activity(asks: bool) -> Panel {
    let turn = |text: &str| AetherTurn { id: 0, ts: 0, role: "user".into(), text: text.into() };
    let (_, plain) = channel();
    let (tx, rx) = crate::aether::console_queue::channel();
    let mut panel = Panel::new(Arc::new(Sample), plain).seeded(&[turn(if asks { "lanza un agente que arregle el test que falla" } else { "¿cómo va la misión del chat?" })]);
    panel.set_console_events(rx);
    let mut at = std::time::Instant::now();
    let mut send = |event: AetherEvent, after_ms: u64, argument: Option<&str>| {
        at += std::time::Duration::from_millis(after_ms);
        tx.send(crate::aether::ConsoleMessage::Event(crate::aether::ConsoleEvent { event, emitted_at: at, argument: argument.map(str::to_owned), call: None, duration_ms: None })).unwrap();
    };
    let calls: &[(&str, bool, u64, Option<&str>)] = if asks {
        &[("list_projects", true, 6, None), ("recommend_agent", true, 31, Some("arregla el test que falla"))]
    } else {
        &[
            ("agent_tree", true, 12, None), ("session_read", true, 9, Some("s1")), ("session_read", true, 14, Some("s2")), ("session_read", true, 11, Some("s3")),
            ("session_read", true, 14, Some("s4")), ("mcp_list", true, 0, None), ("git_status", true, 2_300, Some("C:/work/aether")), ("git", true, 22, Some("log --oneline -5")),
            ("git", true, 19, Some("diff --stat main")), ("mission_status", true, 9, Some("mejorar-chat")), ("verification_status", true, 4, None),
            ("terminal_agents", true, 3, None), ("read_file", false, 1, Some("docs/plan.md")),
        ]
    };
    for (tool, ok, took, argument) in calls {
        send(AetherEvent::ToolStart { tool: (*tool).into(), summary: String::new() }, 0, None);
        send(AetherEvent::Tool { tool: (*tool).into(), ok: *ok, summary: String::new() }, *took, *argument);
    }
    if asks {
        send(AetherEvent::ToolStart { tool: "dispatch_mission".into(), summary: "C:/work/aether".into() }, 0, None);
        send(AetherEvent::ToolWaiting { tool: "dispatch_mission".into(), summary: "esperando confirmación".into() }, 40, None);
        send(AetherEvent::Confirm { title: "Iniciar agente".into(), what: "Claude Code en C:/work/aether: «arregla el test que falla»".into(), danger: vec![], parts: vec![], question: String::new(), expires_at: crate::collector::now_ms() + 120_000 }, 0, None);
    } else {
        send(AetherEvent::Say { text: "La misión **mejorar-chat** sigue en curso. El agente ya rediseñó el árbol de herramientas y ahora corre la verificación.\n\n- Rama `aether/mejorar-chat`: 3 commits, sin conflictos\n- Falta la verificación completa, unos 5 min".into(), is_final: true }, 0, None);
    }
    panel.poll();
    std::mem::forget(tx);
    panel.with_memory_state("available")
}

/// Offline examples for inspecting column layout and wrapping in the design gallery.
fn subprocesses() -> Panel {
    use crate::aether::{activity::{Facts, Outcome, Phase, Update}, ConsoleMessage};
    use std::time::{Duration, Instant};
    let (_, plain) = channel();
    let mut panel = Panel::new(Arc::new(Sample), plain).seeded(&[AetherTurn {
        id: 1, ts: 0, role: "user".into(), text: "Revisa los cambios con Codex en lab-agente y arranca la web aquí.".into(),
    }]);
    let (tx, rx) = crate::aether::console_queue::channel();
    panel.set_console_events(rx);
    let of = |job: &str, place: &str| Facts { job: job.into(), place: place.into(), ..Facts::default() };
    for update in [
        Update { id: 1, tool: "Codex · shell", label: "git status --short · aether".into(),
            phase: Phase::Ended(Outcome::Succeeded), detail: "PC".into(), actions: vec![],
            since: Instant::now(), duration: Some(Duration::from_millis(128)), facts: Facts::default() },
        Update { id: 2, tool: "cloud_machine", label: "Codex · VM lab-agente".into(),
            phase: Phase::Running, detail: "Sesión 34fe1a70c292".into(),
            actions: vec!["$ git diff --stat".into(), "$ cargo test …".into()],
            since: Instant::now() - Duration::from_secs(72), duration: None, facts: of("", "VM lab-agente") },
        Update { id: 3, tool: "project_process", label: "npm run dev · sitio".into(),
            phase: Phase::Running, detail: "PC · p1 · PID 4812 · servidor disponible".into(), actions: vec![],
            since: Instant::now() - Duration::from_secs(12), duration: None,
            facts: Facts { ready: "ya responde en http://localhost:5173".into(), ..of("p1", "PC") } },
        Update { id: 4, tool: "project_process", label: "npm run build · tienda".into(),
            phase: Phase::Ended(Outcome::Failed), detail: "PC · p2 · PID 4990".into(), actions: vec![],
            since: Instant::now(), duration: Some(Duration::from_secs(46)),
            facts: Facts { code: Some(2), reason: "src/caja.ts:42 - error TS2322: no es un texto".into(),
                output: vec!["> tsc --noEmit".into(), "src/caja.ts:42 - error TS2322: no es un texto".into()], ..of("p2", "PC") } },
    ] {
        tx.send(ConsoleMessage::Activity { conversation: None, update }).unwrap();
    }
    panel.poll();
    panel.with_memory_state("available")
}

fn rgb(color: Color, default: &str) -> String {
    match color {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        Color::Cyan => "#00ffff".into(),
        Color::Yellow => "#ffff00".into(),
        Color::Red => "#ff0000".into(),
        Color::Green => "#00ff00".into(),
        Color::Magenta => "#ff00ff".into(),
        Color::Gray => "#c0c0c0".into(),
        Color::DarkGray => "#808080".into(),
        _ => default.into(),
    }
}

pub(super) fn html(buf: &Buffer) -> String {
    let mut out = String::from("<pre>");
    for y in 0..buf.area.height {
        let mut skip = false;
        for x in 0..buf.area.width {
            if std::mem::take(&mut skip) {
                continue;
            }
            let cell = &buf[(x, y)];
            let wide = ratatui::text::Span::raw(cell.symbol()).width() > 1;
            skip = wide;
            let (mut fg, mut bg) = (rgb(cell.fg, "#cccccc"), rgb(cell.bg, "#000000"));
            if cell.modifier.contains(Modifier::REVERSED) {
                std::mem::swap(&mut fg, &mut bg);
            }
            let weight = if cell.modifier.contains(Modifier::BOLD) { ";font-weight:700" } else { "" };
            let dim = if cell.modifier.contains(Modifier::DIM) { ";opacity:.6" } else { "" };
            let struck = if cell.modifier.contains(Modifier::CROSSED_OUT) { ";text-decoration:line-through" } else { "" };
            let width = if wide { ";width:2ch" } else { "" };
            let symbol = cell.symbol().replace('&', "&amp;").replace('<', "&lt;");
            let _ = write!(out, "<span style=\"color:{fg};background:{bg}{weight}{dim}{struck}{width}\">{symbol}</span>");
        }
        out.push('\n');
    }
    out.push_str("</pre>");
    out
}

fn scene(w: u16, h: u16, state: &State, with_data: bool) -> String {
    scene_with(w, h, state, with_data, chat())
}

fn scene_with(w: u16, h: u16, state: &State, with_data: bool, panel: Panel) -> String {
    scene_of(w, h, state, with_data, &panel, |_| {})
}

/// A scene of the detail windows: session `select` of the sample fleet selected in the radar, then `wins` applied the
/// way the keys or a click would, at the size the frame is drawn with.
fn detail_scene(w: u16, h: u16, state: &State, select: &str, wins: &[Win]) -> String {
    scene_of(w, h, state, true, &chat(), |board| {
        if let Some(line) = board.ids.iter().position(|id| id == select) {
            board.act(&Action::Pick { line, fold: false }, NOW);
        }
        for win in wins {
            board.window(*win, detail_size(Rect::new(0, 0, w, h), chatting(state)));
        }
    })
}

fn scene_of(w: u16, h: u16, state: &State, with_data: bool, panel: &Panel, prepare: impl FnOnce(&mut Board)) -> String {
    let mut board = Board::default();
    let balance = crate::deepseek_balance::Report::Ok { available: true, currency: "USD".into(), total: 8.42, granted: 0.0, topped_up: 8.42, updated_ms: NOW };
    let hud = with_data.then(|| hud_model("Observador conectado", &usage(), None, NOW).with_balance(Some(&balance)));
    if with_data {
        board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: -180, events: Some(fleet()) }), NOW);
    }
    prepare(&mut board);
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| {
        render_board_chat(f, state, hud.as_ref(), board.content(), &Picker::default(), with_data.then_some(panel));
        // As the loop does once the frame is drawn; with the default theme it changes nothing.
        super::theme::repaint(f.buffer_mut(), Rect::default());
    }).unwrap();
    html(terminal.backend().buffer())
}

/// The cells of `buf` as the bytes a terminal draws them with (24-bit colours, bold, dim, reversed, struck), one row a line:
/// what `write_the_frames` saves, to look at a scene in a real terminal, with that terminal's own font and glyphs.
fn ansi(buf: &Buffer) -> String {
    let paint = |color: Color, ground: u8| match color {
        Color::Rgb(r, g, b) => format!("{ground};2;{r};{g};{b}"),
        _ => (ground + 1).to_string(),
    };
    let mut out = String::new();
    for y in 0..buf.area.height {
        let mut skip = false;
        for x in 0..buf.area.width {
            if std::mem::take(&mut skip) {
                continue;
            }
            let cell = &buf[(x, y)];
            skip = ratatui::text::Span::raw(cell.symbol()).width() > 1;
            let mut codes = vec!["0".to_owned(), paint(cell.fg, 38), paint(cell.bg, 48)];
            for (modifier, code) in [(Modifier::BOLD, "1"), (Modifier::DIM, "2"), (Modifier::ITALIC, "3"), (Modifier::UNDERLINED, "4"), (Modifier::REVERSED, "7"), (Modifier::CROSSED_OUT, "9")] {
                if cell.modifier.contains(modifier) {
                    codes.push(code.to_owned());
                }
            }
            let _ = write!(out, "\x1b[{}m{}", codes.join(";"), cell.symbol());
        }
        out.push_str("\x1b[0m");
        if y + 1 < buf.area.height {
            out.push_str("\r\n");
        }
    }
    out
}

/// «Riel · Órbita» as a start with every provider read draws it, `w`×`h`: the six quota rows of a full account, the
/// sample `fleet` in the rail or nobody (`quiet`), and a conversation of one question and its answer.
/// The short conversation of the frames: a greeting and its answer.
fn greeting() -> Panel {
    let turn = |role: &str, text: &str| AetherTurn { id: 0, ts: 0, role: role.into(), text: text.into() };
    let (_tx, rx) = channel();
    Panel::new(Arc::new(Sample), rx)
        .seeded(&[turn("user", "hola aether, como vas?"), turn("aether", "¡Hola, Diego! Todo bien por acá.\n\nLas cinco grandes mejoras de Aether ya están integradas en `main`, sin cambios pendientes y sin alertas abiertas.\n\n¿Cómo vas tú?")])
        .with_memory_state("available")
}

/// A conversation of three turns, as a session leaves it: answers of several paragraphs with the sources they read, a
/// turn that used tools, and what the engine reported about each answer (model, effort and how long it took).
fn conversation() -> Panel {
    let turn = |role: &str, minute: u64, text: &str| AetherTurn { id: 0, ts: NOW + minute * MIN, role: role.into(), text: text.into() };
    let (_, plain) = channel();
    let (tx, rx) = crate::aether::console_queue::channel();
    let mut panel = Panel::new(Arc::new(Sample), plain).seeded(&[
        turn("user", 0, "¿en qué quedó la misión del chat?"),
        turn("aether", 1, "La misión **mejorar-chat** terminó ayer y su rama ya está integrada en `main`.\n\nQuedaron tres cambios: el árbol de herramientas plegado en una fila, las respuestas con su marca y el aviso de contexto. La verificación completa pasó antes de integrar.\n\n### Fuentes consultadas (este turno)\n- Misiones (disponible): estado de mejorar-chat\n- Estado de Git (disponible): rama y último commit de C:/work/aether\n- Verificación (disponible): último resultado guardado"),
        turn("user", 4, "¿y cómo van las cuotas?"),
        turn("aether", 5, "Vas bien: a Claude le queda el 58 % de la ventana de cinco horas y a Codex toda. La única baja es la semanal de Claude, con 22 %.\n\n### Fuentes consultadas (este turno)\n- Cuotas (disponible): lectura de hace 2 min"),
        turn("user", 9, "revisa qué está haciendo el agente de hackamine y dime si necesita algo de mí"),
    ]);
    panel.set_console_events(rx);
    let mut at = std::time::Instant::now();
    let mut send = |event: AetherEvent, after_ms: u64, argument: Option<&str>| {
        at += std::time::Duration::from_millis(after_ms);
        tx.send(crate::aether::ConsoleMessage::Event(crate::aether::ConsoleEvent { event, emitted_at: at, argument: argument.map(str::to_owned), call: None, duration_ms: None })).unwrap();
    };
    for (tool, took, argument) in [("agent_tree", 12, None), ("session_read", 140, Some("s1")), ("git_status", 900, Some("C:/work/hackamine2026"))] {
        send(AetherEvent::ToolStart { tool: tool.into(), summary: String::new() }, 0, None);
        send(AetherEvent::Tool { tool: tool.into(), ok: true, summary: String::new() }, took, argument);
    }
    send(AetherEvent::Say { text: "El agente de **hackamine2026** está esperando tu permiso para ejecutar un comando.\n\n- Quiere correr `npm run build` en la rama `feat/mapa`\n- Lleva 4 minutos detenido en esa pregunta\n- No hay conflictos ni cambios sin guardar\n\nSi le das el permiso, sigue solo; no necesita nada más de ti.\n\n### Fuentes consultadas (este turno)\n- Árbol de agentes (disponible): 3 sesiones observadas\n- Historial de sesión (Claude, disponible): página original acotada; no sesión completa\n- Estado de Git (disponible): rama feat/mapa de C:/work/hackamine2026".into(), is_final: true }, 60, None);
    panel.poll();
    std::mem::forget(tx);
    panel.answered_by("deepseek-v4-flash", Some("high"), &[2_300, 1_250, 8_400]).with_memory_state("available")
}

/// That conversation with the list of `orders` in its corner, closed or `open`.
fn with_orders(orders: &[crate::aether::orders::Order], open: bool) -> Panel {
    let mut panel = conversation().with_orders(orders);
    if open { panel.orders.toggle(); }
    panel
}

/// An agent being launched: the card of the mission with its brief and, once `launched`, what AETHER says it did.
fn launch(launched: bool, open: bool) -> Panel {
    use crate::aether::ConfirmPart;
    let (tx, rx) = channel();
    let mut panel = Panel::new(Arc::new(Sample), rx).seeded(&[AetherTurn { id: 0, ts: NOW, role: "user".into(), text: "lanza un agente que refine el chat".into() }]);
    tx.send(AetherEvent::Confirm {
        title: "aether_dispatch_mission".into(), what: "lanzar".into(), danger: Vec::new(), question: String::new(), expires_at: NOW + 60_000,
        parts: vec![
            ConfirmPart::action("Crear un worktree aislado y lanzar Gentle Shell\nModelo: antigravity/gemini-4-neon (recomendado: claude-bridge/claude-opus-5-5)\nEsfuerzo: medium (recomendado)\nPerfil: gemini-anthropic-mix (recomendado: opus-sonnet-deepseek)\nMotivo: lo elegiste tú\nRecomendación: perfil opus-sonnet-deepseek: trabajo normal: Opus diseña, Sonnet, Terra o DeepSeek programan\nCarpeta: C:\\work\\Aether-worktrees\\refinar-el-chat\nRama: aether/refinar-el-chat-7fbebc\nBase: commit 1a8fd71 de C:\\work\\Aether; los cambios sin commitear de tu árbol no entran"),
            ConfirmPart::data("Para qué (Gentle Shell)", "Implementar la propuesta de refinamiento visual del chat de Aether en la terminal, con mejor jerarquía de lectura y una identidad espacial propia."),
            ConfirmPart::prompt("Tarea para Gentle Shell", "Lee primero el handoff: C:\\work\\handoffs\\7fbebc.md"),
            ConfirmPart::data("Otros agentes que mencionará el encargo", "rediseno-chat-y-columnas: El encargo existente abarca la composición de tres columnas y el cuadro de escritura de la misma TUI."),
            ConfirmPart::document("Instrucciones de la misión", "## objective\n\nImplementar la propuesta de refinamiento visual del chat de Aether en la terminal, con mejor jerarquía de lectura y una identidad espacial propia.\n\n## context\n\nLa propuesta busca una estética sobria y editorial, con la claridad de Claude Code y Linear. Referencias de diseño, abiertas a criterio visual: ancho de lectura cómodo y márgenes generosos, más separación entre intervenciones, menos bordes, metadatos discretos, mensajes del usuario diferenciados y respuestas abiertas con firma, modelo secundario y animación sutil al trabajar. La experiencia propuesta incluye acciones contextuales al seleccionar un mensaje, actividad técnica legible durante la respuesta, cuadro de escritura cuidado con modelo y esfuerzo, y una vista de concentración con solo la conversación centrada.\n\n## constraints\n\nNo cambies los atajos existentes.\nCoordina con rediseno-chat-y-columnas.\n\n## acceptance\n\nLas respuestas largas se leen sin esfuerzo a 140 y a 255 columnas."),
        ],
    }).unwrap();
    if launched {
        tx.send(AetherEvent::Say { is_final: true, text: format!("Hecho. Creé el worktree «refinar-el-chat» y lancé Gentle Shell con modelo antigravity/gemini-4-neon, esfuerzo medium.\n\n- **Carpeta:** `C:\\work\\Aether-worktrees\\refinar-el-chat`\n- **Rama:** `aether/refinar-el-chat-7fbebc`; tu árbol y tus terminales no se tocan.\n- **Por comprobar:** que la sesión responda y en qué modelo corre de verdad. La tarea queda pendiente hasta entonces; te aviso.\n- **Aviso:** {}", crate::assistant::actions::launch::WITHOUT_SHARED_CARGO) }).unwrap();
    }
    panel.poll();
    std::mem::forget(tx);
    if open { assert!(panel.fold_user(None)); }
    panel.with_memory_state("available")
}

fn rail_frame(w: u16, h: u16, state: &State, quiet: bool, panel: &Panel) -> Buffer {
    let window = |label: &str, mins: u64, used: f64, resets: u64| UsageWindow { label: label.into(), used_percent: used, window_mins: Some(mins), resets_at: Some(NOW + resets) };
    let mut plans = usage();
    plans.push(PlanUsage {
        agent: Agent::Agy,
        plan: None,
        windows: vec![window("Gem 5h", 300, 0.0, 0), window("Gem Sem", 10_080, 9.0, 7_000 * MIN), window("3P 5h", 300, 0.0, 0), window("3P Sem", 10_080, 16.0, 8_000 * MIN)],
        updated_ms: NOW - 1_467 * MIN,
        source: "t".into(),
    });
    let go = crate::opencode_go_usage::Report::Ok { windows: vec![window("5 hours", 300, 0.0, 200 * MIN), window("Weekly", 10_080, 0.0, 9_000 * MIN), window("Monthly", 43_200, 22.0, 36_000 * MIN)], limited: Vec::new(), updated_ms: NOW };
    let balance = crate::deepseek_balance::Report::Ok { available: true, currency: "USD".into(), total: 0.09, granted: 0.0, topped_up: 0.09, updated_ms: NOW };
    let spend = [crate::persistence::ApiSpend { provider: "anthropic-api".into(), today_micro_usd: 0, month_micro_usd: 22_040_000, month_unpriced: 0 }];
    let hud = hud_model("Observador conectado", &plans, None, NOW).with_balance(Some(&balance)).with_opencode_go(Some(&go), NOW).with_spend(&spend);
    let mut board = Board::default();
    board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: -180, events: Some(if quiet { Vec::new() } else { fleet() }) }), NOW);
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| render_board_chat(f, state, Some(&hud), board.content(), &Picker::default(), Some(panel))).unwrap();
    terminal.backend().buffer().clone()
}

/// Frames of «Riel · Órbita» for a real terminal, where the font, the half blocks and the colours are the ones the
/// user sees (the HTML page approximates them). It is an ignored test and writes only where it is told:
///
/// ```text
/// AETHER_TUI_FRAMES=<folder> cargo test --lib tui::preview::write_the_frames -- --ignored
/// ```
///
/// One `<name>-<columns>x<rows>.ans` a scene and size (`AETHER_TUI_FRAME_SIZES`, as `255x62,140x44`, names other
/// sizes); `type` one in a terminal at least that large to see it.
#[test]
#[ignore = "design preview: writes ANSI frames when AETHER_TUI_FRAMES names a folder"]
fn write_the_frames() {
    let Some(dir) = std::env::var_os("AETHER_TUI_FRAMES").map(std::path::PathBuf::from) else { return };
    let sizes = std::env::var("AETHER_TUI_FRAME_SIZES").unwrap_or_else(|_| "255x62,200x50,140x44,110x40".into());
    let sizes: Vec<(u16, u16)> = sizes.split(',').filter_map(|size| size.trim().split_once('x')).filter_map(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).collect();
    let mut typing = State::default();
    typing.focus = Focus::Input;
    typing.input = "quisiera mejorar la interfaz".into();
    typing.cursor = typing.input.len();
    std::fs::create_dir_all(&dir).unwrap();
    for (w, h) in sizes {
        let (short, long, mut opened) = (greeting(), conversation(), conversation());
        let (asked, read, launched, unmarked) = (launch(false, false), launch(false, true), launch(true, false), unmarked());
        // The sources of an answer in view, opened as Alt+O opens them: a frame first, so the panel knows its rows.
        rail(|| { rail_frame(w, h, &typing, false, &opened); String::new() });
        opened.detail_key(false);
        for (name, state, quiet, panel) in [("sin-agentes", &typing, true, &short), ("escribiendo", &typing, false, &short), ("navegando", &State::default(), false, &short), ("conversacion", &typing, false, &long), ("fuentes-abiertas", &typing, false, &opened), ("lanzar", &typing, false, &asked), ("lanzar-abierto", &typing, false, &read), ("lanzado", &typing, false, &launched), ("sin-marcas", &typing, false, &unmarked)] {
            let frame = rail(|| ansi(&rail_frame(w, h, state, quiet, panel)));
            std::fs::write(dir.join(format!("{name}-{w}x{h}.ans")), frame).unwrap();
        }
    }
}

/// The turn of `activity` opened the way the key opens it: drawn folded first, so the panel knows its view, then Ctrl+O.
fn activity_opened(w: u16, h: u16, state: &State) -> String {
    let mut panel = activity(false);
    scene_of(w, h, state, true, &panel, |_| {});
    panel.toggle_activity();
    scene_of(w, h, state, true, &panel, |_| {})
}

/// The Bandeja (bandeja S1) open over the sample board, `moves` times `j` from its first item: the fleet's permission
/// (Codex) and error (agy), an AETHER question, a mission's ready branch and the two quota windows that run low. With
/// `empty`, nothing waits.
fn inbox_scene(w: u16, h: u16, moves: usize, empty: bool) -> String {
    use crate::aether::dispatch::tools::{MissionNote, MissionOutcome, Ready};
    let mut board = Board::default();
    let hud = hud_model("Observador conectado", &usage(), None, NOW);
    board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: -180, events: Some(fleet()) }), NOW);
    let ready = Ready { base: "main".into(), ahead: 3, behind: 0, files: vec!["src/search.ts".into(), "src/search.test.ts".into(), "src/normalize.ts".into()] };
    let missions = [MissionNote { id: "m1".into(), slug: "busqueda-sin-tildes".into(), label: "DeepSeek".into(), branch: "aether/busqueda-sin-tildes-3f2a1c".into(), folder: "C:/work/voybus-busqueda".into(), hosted: String::new(), settled_ms: NOW - 8 * MIN, outcome: MissionOutcome::Ready(ready) }];
    let question = inbox::Asked { title: "Borrar la rama feat/old".into(), what: "git branch -D feat/old en C:/work/voybus".into(), danger: false, asked_at: NOW - MIN, expires_at: NOW + 45_000 };
    let items = if empty {
        Vec::new()
    } else {
        inbox::items(&inbox::Sources { rows: &board.rows, events: &board.events, hosted: &board.hosted, question: Some(question), missions: &missions, lows: hud.lows() })
    };
    board.inbox.open(items.clone());
    for _ in 0..moves {
        let entries = board.inbox.entries(items.clone());
        board.inbox.apply(inbox::Tray::Move(1), &entries);
    }
    let entries = board.inbox.entries(items);
    sheet_html(w, h, &board, &hud, &entries, None)
}

/// The board and the chat with the open Bandeja over them, its selected terminal showing `screen`.
fn sheet_html(w: u16, h: u16, board: &Board, hud: &super::hud::HudModel, entries: &[inbox::Entry], screen: Option<&[String]>) -> String {
    let panel = chat();
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal
        .draw(|f| {
            render_board_chat(f, &State::default(), Some(hud), board.content(), &Picker::default(), Some(&panel));
            inbox::render(f, &board.inbox, entries, screen, NOW);
        })
        .unwrap();
    html(terminal.backend().buffer())
}

/// The Bandeja on a permission of a Claude Code terminal Aether hosts (bandeja S4–S5): its dialog on screen, so `1`
/// and `3` answer it, the first one lit; with `answered`, after `1`, on to the next one with the first marked answered.
fn inbox_answer_scene(answered: bool) -> String {
    let mut board = Board::default();
    let hud = hud_model("Observador conectado", &usage(), None, NOW);
    board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: -180, events: Some(fleet()) }), NOW);
    let claude = inbox::Item {
        id: "perm:h1".into(),
        need: inbox::Need::Permission { tool: Some("Bash".into()), detail: Some("npm test".into()) },
        agent: Some(("claude".into(), None)),
        cloud_profile: None,
        project: Some("c:/work/hackamine2026".into()),
        model: Some("claude-opus-4-8".into()),
        since: Some(NOW - 2 * MIN),
        row: Some("c".into()),
        hosted: Some("h1".into()),
    };
    let mut items = vec![claude];
    items.extend(inbox::items(&inbox::Sources { rows: &board.rows, events: &board.events, hosted: &board.hosted, question: None, missions: &[], lows: hud.lows() }));
    let screen: Vec<String> = [
        "● Bash(npm test)",
        "  ⎿  Running…",
        "",
        " Bash command",
        "   npm test",
        "   Run the test suite",
        "",
        " Do you want to proceed?",
        " ❯ 1. Yes",
        "   2. Yes, and don't ask again for npm test commands in C:\\work\\hackamine2026",
        "   3. No, and tell Claude what to do differently (esc)",
    ]
    .map(str::to_owned)
    .to_vec();
    board.inbox.open(items.clone());
    if answered {
        let entries = board.inbox.entries(items.clone());
        board.inbox.answered(&entries, "respondiste: sí");
        let entries = board.inbox.entries(items.clone());
        board.inbox.apply(inbox::Tray::Select(0), &entries);
    }
    let entries = board.inbox.entries(items);
    sheet_html(140, 44, &board, &hud, &entries, Some(&screen))
}

/// What the sample Claude Code terminal shows when it is opened.
const CLAUDE_SCREEN: &[u8] = "\x1b[38;5;209m✻\x1b[0m \x1b[1mWelcome to Claude Code\x1b[0m\r\n\r\n\
    \x1b[2m> \x1b[0mcorre los tests y arregla lo que falle\r\n\r\n\
    \x1b[32m●\x1b[0m Bash(npm test)\r\n  \x1b[2m⎿  388 passing\x1b[0m\r\n\r\n\
    \x1b[32m●\x1b[0m Todos los tests pasan; no hubo nada que arreglar.\r\n\r\n\
    \x1b[2m╭───\x1b[0m\r\n\x1b[2m│\x1b[0m > "
    .as_bytes();

/// A hosted terminal opened with «Riel · Órbita» (bandeja-riel-orbita S11): full screen under one row of tabs.
fn terminal_scene(w: u16, h: u16) -> String {
    use super::terminal_view::{test_session, Attached, FakeHost};
    let sessions = vec![test_session("t1", "claude", true), test_session("t2", "codex", true), test_session("t3", "opencode", true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", CLAUDE_SCREEN)]);
    let mut board = Board::default();
    board.sync_hosted(sessions.clone(), NOW);
    let mut view = Attached::open(&sessions[0], Rect::new(0, 0, w, h), host.config());
    assert!(host.wait(|_| view.current().term().parser.screen().contents().contains("388 passing")), "{:?}", host.ops());
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| super::render_attached(f, &State::default(), None, &board, &Picker::default(), None, &mut view)).unwrap();
    for worker in view.close() {
        worker.join().unwrap();
    }
    html(terminal.backend().buffer())
}

/// `panel` while a live run is at its fourth step of seven (bandeja-riel-orbita S13).
fn running(mut panel: Panel) -> Panel {
    panel.live_test.track(|| Some(crate::live_test::Progress { done: 3, total: 7 }));
    panel
}

/// `panel` with `/live` open on a run at its fourth step of seven, testing Aether's own screen (bandeja-riel-orbita S13).
fn live_open(mut panel: Panel) -> Panel {
    let screen = [
        " AETHER                                   observador en vivo",
        "",
        "  agent-radar",
        "  ❯ ✻ claude          trabajando",
        "    ○ codex           espera tu permiso",
        "",
        "  ╭──────────────────────────────────────────╮",
        "  │ Bash  npm test                           │",
        "  │ ❯ 1. Sí   2. Sí, y no volver a preguntar │",
        "  ╰──────────────────────────────────────────╯",
    ]
    .join("\n");
    let summary = [
        "Isolated Aether TUI",
        "Current: 4/7",
        "1. [Passed] abrir Aether — launch",
        "2. [Passed] preguntar «¿cómo va todo?» — type",
        "3. [Key sent] ir al riel con Tab — key",
        "4. [Running] abrir la terminal de codex — key",
        "5. [Pending] responder el permiso — key",
        "6. [Pending] volver con Ctrl+] — key",
        "7. [Pending] revisar el resumen de AETHER — capture",
    ]
    .join("\n");
    panel.live_test.show(crate::live_test::Snapshot {
        summary,
        screen,
        url: None,
    });
    running(panel)
}

/// `panel` with «Mientras no estabas» told (bandeja-riel-orbita S15): an error, a loop, who waits now, two finished turns.
fn away_told(mut panel: Panel) -> Panel {
    let now = crate::collector::now_ms();
    let row = |id: &str, kind, agent: &str, folder: &str, count, files, turns| crate::away::Row {
        id: id.into(), kind, ts: now, agent: agent.into(), folder: folder.into(), subject: String::new(), count, files, turns,
        resolved: false, from_storage: false,
    };
    use crate::away::RowKind::{Finished, Red};
    let report = crate::away::AwayReport {
        rows: vec![
            row("error:s1", Red, "codex", "api", None, None, None),
            row("loop:s2", Red, "claude", "web", Some(4), None, None),
            row("finished:s3:1", Finished, "claude", "agent-radar", None, Some(6), Some(3)),
            row("finished:s4:1", Finished, "opencode", "docs", None, Some(1), Some(1)),
        ],
        more: 0,
        partial: false,
    };
    let waiting = [super::away::Waiting { who: "claude".into(), folder: "agent-radar".into(), since: now - 3 * 60_000 }];
    if let Some(body) = super::away::message(&report, &waiting, now, |agent| super::theme::display_name(agent, None).to_owned()) {
        panel.note_away(body);
    }
    panel
}

/// «Cambios» over a small real repository, after `keys`: `t` is Tab, `r` is →, `s` is Ctrl+S, the rest are themselves.
fn changes_scene(w: u16, h: u16, keys: &str, conflict: bool) -> String {
    use crossterm::event::{KeyCode, KeyModifiers};
    let keys: Vec<_> = keys
        .chars()
        .map(|c| match c {
            't' => (KeyCode::Tab, KeyModifiers::NONE),
            'r' => (KeyCode::Right, KeyModifiers::NONE),
            's' => (KeyCode::Char('s'), KeyModifiers::CONTROL),
            c => (KeyCode::Char(c), KeyModifiers::NONE),
        })
        .collect();
    html(&super::changes::tests::scene(w, h, &keys, conflict))
}

/// What AETHER sent an agent (`h`), after `tabs` times Tab.
fn handoff_scene(w: u16, h: u16, tabs: usize) -> String {
    let mut state = State::default();
    state.open_doc(super::handoff::tests::sample());
    super::measure_help(Rect::new(0, 0, w, h), &mut state, None);
    for _ in 0..tabs {
        state.handle(crossterm::event::KeyEvent::from(crossterm::event::KeyCode::Tab));
    }
    scene(w, h, &state, true)
}

/// A scene drawn with «Riel · Órbita» on (bandeja-riel-orbita S8), the classic interface back afterwards.
fn rail(scene: impl FnOnce() -> String) -> String {
    super::interface::set(super::interface::Interface::Rail);
    let page = scene();
    super::interface::set(super::interface::Interface::Classic);
    page
}

/// A scene drawn with a design of the prototype in the theme `dress`, the classic interface and the default theme back
/// afterwards.
fn design(interface: super::interface::Interface, dress: &str, scene: impl FnOnce() -> String) -> String {
    super::interface::set(interface);
    assert!(super::theme::wear(dress), "{dress}");
    let page = scene();
    super::theme::wear("constelación");
    super::interface::set(super::interface::Interface::Classic);
    page
}

/// Drive the same wrapping and folding path as the live transcript. The preview never opens a provider.
fn quoted_preview(view: super::inspector::View, expanded: bool) -> String {
    let mut state = State::default();
    state.focus = Focus::Input;
    state.inspector = view;
    let mut history = turns();
    // Longer than what a message shows unopened, so both the folded and the open one are seen.
    let steps = (4..=20).map(|n| format!("{n}. Comprueba el paso {n} de la lista.")).collect::<Vec<_>>().join("\n");
    history[2].text = format!("> No ha pedido ningún permiso todavía.\n\nAntes de continuar:\n1. Revisa la salida.\n2. Explica los errores.\n3. No cambies los permisos.\n{steps}");
    let (_tx, rx) = channel();
    let mut panel = Panel::new(Arc::new(Sample), rx).seeded(&history);
    rail(|| {
        let draw = |panel: &Panel| scene_of(168, 52, &state, true, panel, |_| {});
        let folded = draw(&panel);
        if !expanded { return folded; }
        assert!(panel.fold_user(None));
        draw(&panel)
    })
}

fn reader_preview() -> String {
    let blocks = super::chat::code_view::code_blocks(chat().log());
    let mut reader = super::chat::code_view::Viewer::with_blocks(blocks, 0).expect("sample Rust block");
    reader.toggle_fullscreen();
    reader.toggle_line_numbers();
    let mut terminal = Terminal::new(TestBackend::new(96, 24)).unwrap();
    terminal.draw(|frame| {
        let area = frame.area();
        reader.render(frame, area);
    }).unwrap();
    html(terminal.backend().buffer())
}

/// `scenes`, each with its title, as one HTML page.
fn page(scenes: &[(String, String)]) -> String {
    let mut page = String::from(
        "<!doctype html><meta charset=\"utf-8\"><title>AETHER TUI</title><style>body{background:#05060b;color:#99a;font:13px system-ui;margin:24px}\
         pre{font:15px/1.25 'Cascadia Mono','Cascadia Code',Consolas,monospace;display:inline-block;margin:6px 0 28px;border:1px solid #1c2030}pre span{display:inline-block;width:1ch;height:1.25em;overflow:hidden;vertical-align:top}h2{font-weight:500;margin:0}</style>",
    );
    for (title, body) in scenes {
        let _ = write!(page, "<section><h2>{title}</h2>{body}</section>");
    }
    // `?s=<n>` keeps scene `n` alone, for a screenshot of one scene.
    page.push_str("<script>const s=new URLSearchParams(location.search).get('s');if(s!==null)document.querySelectorAll('section').forEach((e,i)=>{if(i!=s)e.remove()})</script>");
    page
}

#[test]
#[ignore = "design preview: writes an HTML page when AETHER_TUI_PREVIEW names a file"]
fn write_the_preview_page() {
    use super::chat::orders::tests::{asking, begun, two};
    use super::interface::Interface::{Colony, Horizon, Orbit};
    let Some(path) = std::env::var_os("AETHER_TUI_PREVIEW") else { return };
    let state = |focus: Focus, input: &str, command: bool, modal: bool| {
        let mut state = State::default();
        (state.focus, state.input, state.cursor) = (focus, input.to_owned(), input.len());
        (state.command_mode, state.command_prefix) = (command, '/');
        state.modal = modal.then_some(Modal::Provider);
        state
    };
    let typing = state(Focus::Input, "y ahora el modal", false, false);
    let command = state(Focus::Input, "provider", true, false);
    let slash = state(Focus::Input, "/", false, false);
    let modal = state(Focus::Navigation, "", false, true);
    // `?` or F1 (terminal-manager S10): the help window, the legend of the sky and every shortcut, floats over the panels.
    let mut legend = State::default();
    legend.modal = Some(Modal::Legend);
    let scenes = [
        ("140×44 · navegación", scene(140, 44, &State::default(), true)),
        ("140×44 · escribiendo", scene(140, 44, &typing, true)),
        ("140×44 · proveedor", scene(140, 44, &modal, true)),
        ("100×32 · comando", scene(100, 32, &command, true)),
        ("100×32 · vista previa de comandos (/)", scene(100, 32, &slash, true)),
        ("84×44 · apilado", scene(84, 44, &State::default(), true)),
        ("120×30 · sin lectura", scene(120, 30, &State::default(), false)),
        ("140×70 · conversación", scene(140, 70, &typing, true)),
        ("140×44 · respuestas de un modelo que no marca nada", scene_with(140, 44, &typing, true, unmarked())),
        ("140×44 · AETHER esperando el resultado de una herramienta", scene_with(140, 44, &typing, true, working("investigando"))),
        ("100×32 · AETHER pensando", scene_with(100, 32, &State::default(), true, working("pensando"))),
        ("140×44 · AETHER lanzando el agente elegido", scene_with(140, 44, &typing, true, starting())),
        ("80×24 · AETHER lanzando el agente elegido", scene_with(80, 24, &typing, true, starting())),
        ("140×44 · AETHER con dos agentes trabajando", scene_with(140, 44, &typing, true, followed())),
        ("80×24 · AETHER con dos agentes trabajando", scene_with(80, 24, &typing, true, followed())),
        ("140×44 · AETHER usando tu computador", scene_with(140, 44, &typing, true, on_the_desktop())),
        ("80×24 · AETHER usando tu computador", scene_with(80, 24, &typing, true, on_the_desktop())),
        // The detail windows: the overview, a window open, the sheet of a sub-agent, the message, the one-row layout.
        ("140×44 · detalle · resumen (subagentes dentro de la sesión, uno fallido)", detail_scene(140, 44, &State::default(), "c", &[])),
        ("140×44 · detalle · Subagentes (sesiones hijas)", detail_scene(140, 44, &State::default(), "g", &[Win::Open(Pane::Subagents)])),
        ("140×44 · detalle · ficha de un subagente", detail_scene(140, 44, &State::default(), "c", &[Win::Open(Pane::Subagents), Win::Enter])),
        ("140×44 · detalle · Mensaje con formato", detail_scene(140, 44, &State::default(), "g", &[Win::Open(Pane::Message)])),
        ("100×32 · detalle · compacto (escribiendo a AETHER)", detail_scene(100, 32, &typing, "g", &[])),
        ("140×44 · ayuda (? o F1)", scene(140, 44, &legend, true)),
        // The Bandeja (`!`): one scene per kind of thing that waits, the empty one, and the whole screen when it does not fit.
        ("140×44 · Bandeja (!) · permiso", inbox_scene(140, 44, 0, false)),
        ("140×44 · Bandeja · se detuvo", inbox_scene(140, 44, 1, false)),
        ("140×44 · Bandeja · pregunta de AETHER", inbox_scene(140, 44, 2, false)),
        ("140×44 · Bandeja · rama lista", inbox_scene(140, 44, 3, false)),
        ("140×44 · Bandeja · cuota", inbox_scene(140, 44, 4, false)),
        ("140×44 · Bandeja · nada te espera", inbox_scene(140, 44, 0, true)),
        ("140×44 · Bandeja · permiso de Claude Code con respuestas (1 · 3)", inbox_answer_scene(false)),
        ("140×44 · Bandeja · permiso respondido", inbox_answer_scene(true)),
        ("88×30 · Bandeja a pantalla completa", inbox_scene(88, 30, 0, false)),
        // The activity of a turn (2026-12-09): one row, the same turn opened with Ctrl+O, a call that waits, and narrow.
        ("140×44 · actividad del turno plegada", scene_with(140, 44, &typing, true, activity(false))),
        ("140×44 · actividad del turno abierta (Ctrl+O)", activity_opened(140, 44, &typing)),
        ("140×44 · actividad · una llamada espera confirmación", scene_with(140, 44, &typing, true, activity(true))),
        ("84×44 · actividad del turno plegada", scene_with(84, 44, &typing, true, activity(false))),
        ("84×44 · actividad del turno abierta (Ctrl+O)", activity_opened(84, 44, &typing)),
        ("140×44 · comandos y subprocesos · PC y VM", scene_with(140, 44, &typing, true, subprocesses())),
        ("64×32 · comandos y subprocesos · ventana estrecha", scene_with(64, 32, &typing, true, subprocesses())),
        ("140×44 · detalle de herramienta", scene_with(140, 44, &typing, true, tool_detail())),
        ("80×24 · detalle de herramienta", scene_with(80, 24, &typing, true, tool_detail())),
        ("140×44 · Riel · navegación (/interfaz riel)", rail(|| scene(140, 44, &State::default(), true))),
        ("140×44 · Riel · escribiendo", rail(|| scene(140, 44, &typing, true))),
        ("140×44 · Riel · sin observador (lo imprescindible de la barra, sobre el chat)", rail(|| scene(140, 44, &typing, false))),
        ("200×50 · Riel · pantalla ancha: el chat toma todo lo que dejan el riel y la columna derecha", rail(|| scene(200, 50, &typing, true))),
        ("110×40 · Riel · sin columna derecha (bajo 138): las cuotas en una línea sobre el chat", rail(|| scene(110, 40, &typing, true))),
        ("96×40 · Riel · bajo 100 columnas: el layout estrecho de hoy", rail(|| scene(96, 40, &typing, true))),
        // What AETHER sent an agent (`h`): its first section, its last ones, and without room for the index.
        ("140×44 · Handoff (h)", rail(|| handoff_scene(140, 44, 0))),
        ("140×44 · Handoff · petición original", rail(|| handoff_scene(140, 44, 8))),
        ("80×24 · Handoff · sin índice", handoff_scene(80, 24, 3)),
        // «Cambios» (`c`): by agent, by project, the diff with the keys, the editor, its two questions, and a narrow screen.
        ("140×40 · Cambios (c) · por agente", changes_scene(140, 40, "", false)),
        ("140×40 · Cambios · por proyecto", changes_scene(140, 40, "t", false)),
        ("140×40 · Cambios · diff", changes_scene(140, 40, "jjrn", false)),
        ("140×40 · Cambios · editor", changes_scene(140, 40, "jjrexy", false)),
        ("140×40 · Cambios · agente vivo al guardar", changes_scene(140, 40, "jjrexs", false)),
        ("140×40 · Cambios · conflicto al guardar", changes_scene(140, 40, "jjrexss", true)),
        ("80×24 · Cambios · lista", changes_scene(80, 24, "", false)),
        ("80×24 · Cambios · diff", changes_scene(80, 24, "jjr", false)),
        ("140×44 · Riel · Bandeja", rail(|| inbox_scene(140, 44, 0, false))),
        ("140×44 · Riel · de pie en un agente: lo esencial bajo el riel, cursor de su color", rail(|| detail_scene(140, 44, &State::default(), "c", &[]))),
        ("140×44 · Riel · de pie en un subagente (la lista se abre)", rail(|| detail_scene(140, 44, &State::default(), "g", &[]))),
        ("140×44 · Riel · detalle flotante (0)", rail(|| detail_scene(140, 44, &State::default(), "g", &[Win::Open(Pane::Session)]))),
        ("140×44 · Riel · detalle flotante · Subagentes (1)", rail(|| detail_scene(140, 44, &State::default(), "c", &[Win::Open(Pane::Subagents)]))),
        ("140×44 · Riel · terminal a pantalla completa: una fila de pestañas", rail(|| terminal_scene(140, 44))),
        ("140×44 · Riel · pruebas en vivo: una fila del riel, el arco cian de los pasos hechos", rail(|| scene_with(140, 44, &State::default(), true, running(chat())))),
        ("140×44 · Riel · /live abierta: los pasos a la izquierda, la pantalla que se prueba de protagonista", rail(|| scene_with(140, 44, &State::default(), true, live_open(chat())))),
        ("140×44 · Riel · «Mientras no estabas»: lo que falló, quién te espera y lo que terminó", rail(|| scene_with(140, 44, &State::default(), true, away_told(chat())))),
        ("168×52 · Riel · cita y mensaje plegado", quoted_preview(super::inspector::View::General, false)),
        ("168×52 · Riel · mensaje desplegado (Alt+U)", quoted_preview(super::inspector::View::General, true)),
        ("168×52 · Riel · agente (F4)", quoted_preview(super::inspector::View::Agent, false)),
        ("168×52 · Riel · memoria (F4)", quoted_preview(super::inspector::View::Memory, false)),
        ("96×24 · código · numeración y pantalla completa (F6, F2, F11)", reader_preview()),
        // The three designs of the prototype, each in its own theme, then with the list open, at work and in another one.
        ("160×50 · Órbita · nebulosa", design(Orbit, "nebulosa", || scene(160, 50, &typing, true))),
        ("160×50 · Órbita · en los agentes", design(Orbit, "nebulosa", || scene(160, 50, &State::default(), true))),
        ("110×40 · Órbita · sin columna derecha", design(Orbit, "nebulosa", || scene(110, 40, &typing, true))),
        ("160×50 · Horizonte · medianoche", design(Horizon, "medianoche", || scene(160, 50, &typing, true))),
        ("160×50 · Horizonte · la lista de agentes sobre el chat (Esc)", design(Horizon, "medianoche", || scene(160, 50, &State::default(), true))),
        ("160×50 · Horizonte · trabajando", design(Horizon, "medianoche", || scene_with(160, 50, &typing, true, working("investigando")))),
        ("160×50 · Colonia · marte", design(Colony, "marte", || scene(160, 50, &typing, true))),
        ("160×50 · Colonia · la lista de agentes sobre el chat (Esc)", design(Colony, "marte", || scene(160, 50, &State::default(), true))),
        ("210×60 · Colonia · pantalla ancha", design(Colony, "marte", || scene(210, 60, &typing, true))),
        ("160×50 · Órbita · alba, el tema claro", design(Orbit, "alba", || scene(160, 50, &typing, true))),
        ("160×50 · Horizonte · aurora", design(Horizon, "aurora", || scene(160, 50, &typing, true))),
        ("160×50 · Colonia · selene", design(Colony, "selene", || scene(160, 50, &typing, true))),
        // The list of orders over the corner of the chat: closed, open, with an agent on each step, with one that waits for the
        // user, beside the list of agents, by day, and where there is less and less room.
        ("160×50 · Órbita · lista de encargos", design(Orbit, "nebulosa", || scene_with(160, 50, &typing, true, with_orders(&two(), false)))),
        ("160×50 · Órbita · lista de encargos desplegada (Ctrl+T)", design(Orbit, "nebulosa", || scene_with(160, 50, &typing, true, with_orders(&two(), true)))),
        ("160×50 · Órbita · un encargo que empieza, con sus agentes", design(Orbit, "nebulosa", || scene_with(160, 50, &typing, true, with_orders(&[begun()], true)))),
        ("160×50 · Horizonte · un solo encargo", design(Horizon, "medianoche", || scene_with(160, 50, &typing, true, with_orders(&two()[..1], false)))),
        ("160×50 · Horizonte · un solo encargo, desplegado", design(Horizon, "medianoche", || scene_with(160, 50, &typing, true, with_orders(&two()[..1], true)))),
        ("160×50 · Horizonte · con la lista de agentes al lado (Esc)", design(Horizon, "medianoche", || scene_with(160, 50, &State::default(), true, with_orders(&two(), true)))),
        ("160×50 · Colonia · un encargo te necesita", design(Colony, "marte", || scene_with(160, 50, &typing, true, with_orders(&asking(), false)))),
        ("160×50 · Colonia · un encargo te necesita, desplegado", design(Colony, "marte", || scene_with(160, 50, &typing, true, with_orders(&asking(), true)))),
        ("160×50 · Órbita · alba · un encargo te necesita", design(Orbit, "alba", || scene_with(160, 50, &typing, true, with_orders(&asking(), true)))),
        ("140×44 · Riel · lista de encargos desplegada", rail(|| scene_with(140, 44, &typing, true, with_orders(&two(), true)))),
        ("100×32 · chat estrecho · lista de encargos desplegada", scene_with(100, 32, &typing, true, with_orders(&two(), true))),
        ("100×26 · chat bajo · la lista de encargos cuenta los pasos hechos en una fila", scene_with(100, 26, &typing, true, with_orders(&two(), true))),
        ("84×30 · sitio solo para la lista de encargos plegada", scene_with(84, 30, &typing, true, with_orders(&two(), true))),
    ];
    std::fs::write(path, page(&scenes.map(|(title, body)| (title.to_owned(), body)))).unwrap();
}
