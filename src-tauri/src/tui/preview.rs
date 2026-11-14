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
use super::keys::{Focus, Modal, State};
use super::provider::Picker;
use super::radar::Coverage;
use super::{render_board_chat, Board, Mirror};
use crate::aether::AetherEvent;
use crate::model::{Agent, AgentEvent, Kind};
use crate::persistence::AetherTurn;
use crate::usage::{PlanUsage, UsageWindow};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;
use std::fmt::Write as _;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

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
    let (open, gate) = channel();
    let (tx, rx) = channel();
    let mut panel = Panel::new(Arc::new(Held { gate: Mutex::new(gate), open }), rx).seeded(&turns()[..2]);
    panel.submit("¿y qué hacen ahora los demás agentes?");
    for event in [
        AetherEvent::Tool { tool: "agent_status".into(), ok: true, summary: String::new() },
        AetherEvent::Tool { tool: "session_read".into(), ok: true, summary: String::new() },
        AetherEvent::State { state },
    ] {
        tx.send(event).unwrap();
    }
    panel.poll();
    panel.set_frame(49);
    std::mem::forget(tx);
    panel.with_memory_state("available")
}

fn session(agent: Agent, source: Option<&str>, id: &str, kind: Kind, age_ms: u64, project: &str) -> AgentEvent {
    let mut e = AgentEvent::new(agent, id, NOW - age_ms, kind);
    e.source = source.map(str::to_owned);
    e.project = Some(project.to_owned());
    e
}

fn fleet() -> Vec<AgentEvent> {
    let mut tool = session(Agent::Claude, None, "c", Kind::ToolStart, 2 * MIN, "C:/work/hackamine2026");
    tool.tool = Some("Bash".into());
    tool.call_id = Some("t".into());
    let mut rose = session(Agent::Claude, Some("gentle-shell"), "g", Kind::Prompt, 20_000, "C:/work/agent-radar");
    rose.model = Some("claude-opus-5-5".into());
    let mut said = session(Agent::Claude, Some("gentle-shell"), "g", Kind::Message, 10_000, "C:/work/agent-radar");
    said.text = Some("Rediseñé las baterías de cuota con sub-bloques de un octavo y un degradado por nivel. Los tests del panel siguen en verde.".into());
    let mut sub = session(Agent::Claude, Some("gentle-shell"), "s1", Kind::Prompt, 30_000, "C:/work/agent-radar");
    sub.parent_session_id = Some("g".into());
    let mut sub2 = session(Agent::Codex, Some("gentle-shell"), "s2", Kind::TurnEnd, 90_000, "C:/work/agent-radar");
    sub2.parent_session_id = Some("g".into());
    let edit = |age: u64, path: &str| {
        let mut e = session(Agent::Claude, Some("gentle-shell"), "g", Kind::ToolStart, age, "C:/work/agent-radar");
        e.tool = Some("Edit".into());
        e.detail = Some(path.into());
        e
    };
    vec![
        rose,
        edit(18_000, "C:/work/agent-radar/src-tauri/src/tui/theme.rs (+40/-12)"),
        edit(16_000, "C:/work/agent-radar/src-tauri/src/tui/chat.rs (+9/-2)"),
        edit(14_000, "C:/work/agent-radar/src-tauri/src/tui/quota.rs (+120/-80)"),
        said,
        sub,
        sub2,
        tool,
        session(Agent::Codex, None, "x", Kind::PermissionRequest, 3 * MIN, "C:/work/hackamine2026"),
        session(Agent::Agy, None, "a", Kind::Error, 4 * MIN, "C:/work/voybus"),
        session(Agent::Deepseek, None, "d", Kind::TurnEnd, 50 * MIN, "C:/work/voybus"),
        session(Agent::Opencode, None, "o", Kind::Prompt, 6 * MIN, "C:/work/notes"),
    ]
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
        AetherEvent::Confirm { title: "Borrar la rama feat/old".into(), what: "git branch -D feat/old".into(), danger: vec!["no se puede deshacer".into()], expires_at: 0 },
    ] {
        tx.send(event).unwrap();
    }
    panel.poll();
    std::mem::forget(tx);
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

fn html(buf: &Buffer) -> String {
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
            let width = if wide { ";width:2ch;overflow:hidden" } else { "" };
            let symbol = cell.symbol().replace('&', "&amp;").replace('<', "&lt;");
            let _ = write!(out, "<span style=\"color:{fg};background:{bg}{weight}{dim}{width}\">{symbol}</span>");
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
    let mut board = Board::default();
    let balance = crate::deepseek_balance::Report::Ok { available: true, currency: "USD".into(), total: 8.42, granted: 0.0, topped_up: 8.42, updated_ms: NOW };
    let hud = with_data.then(|| hud_model("Observador conectado", &usage(), None, NOW).with_balance(Some(&balance)));
    if with_data {
        board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: -180, events: Some(fleet()) }), NOW);
    }
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| render_board_chat(f, state, hud.as_ref(), board.content(), &Picker::default(), with_data.then_some(&panel))).unwrap();
    html(terminal.backend().buffer())
}

#[test]
#[ignore = "design preview: writes an HTML page when AETHER_TUI_PREVIEW names a file"]
fn write_the_preview_page() {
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
    let scenes = [
        ("140×44 · navegación", scene(140, 44, &State::default(), true)),
        ("140×44 · escribiendo", scene(140, 44, &typing, true)),
        ("140×44 · proveedor", scene(140, 44, &modal, true)),
        ("100×32 · comando", scene(100, 32, &command, true)),
        ("100×32 · vista previa de comandos (/)", scene(100, 32, &slash, true)),
        ("84×44 · apilado", scene(84, 44, &State::default(), true)),
        ("120×30 · sin lectura", scene(120, 30, &State::default(), false)),
        ("140×70 · conversación", scene(140, 70, &typing, true)),
        ("140×44 · AETHER buscando información", scene_with(140, 44, &typing, true, working("investigando"))),
        ("100×32 · AETHER pensando", scene_with(100, 32, &State::default(), true, working("pensando"))),
    ];
    let mut page = String::from(
        "<!doctype html><meta charset=\"utf-8\"><title>AETHER TUI</title><style>body{background:#05060b;color:#99a;font:13px system-ui;margin:24px}\
         pre{font:15px/1.25 'Cascadia Mono','Cascadia Code',Consolas,monospace;display:inline-block;margin:6px 0 28px;border:1px solid #1c2030}pre span{display:inline-block;height:1.25em;vertical-align:top}h2{font-weight:500;margin:0}</style>",
    );
    for (title, body) in scenes {
        let _ = write!(page, "<section><h2>{title}</h2>{body}</section>");
    }
    // `?s=<n>` keeps scene `n` alone, for a screenshot of one scene.
    page.push_str("<script>const s=new URLSearchParams(location.search).get('s');if(s!==null)document.querySelectorAll('section').forEach((e,i)=>{if(i!=s)e.remove()})</script>");
    std::fs::write(path, page).unwrap();
}
