//! Every selection window on one page: the pickers of `/model`, `/effort`, `/resume`, `/theme` and the other command
//! lists, the choice of agent and model before a launch, the new-terminal window and the `/` and `@` popups.
//!
//! It is an ignored test, as the rest of the preview, and writes only where it is told:
//!
//! ```text
//! AETHER_TUI_SELECTORS=<file.html> cargo test --lib tui::preview::selectors -- --ignored
//! ```
use super::*;
use crate::aether::{GentleLaunchChoice, LaunchFacts, LaunchSelection, QueuedLaunch};
use crate::assistant::engine::EngineCapability;
use crate::terminal::gentle_profiles::ProfileInfo;
use crate::tui::commands::choices::{self, Data};
use crate::tui::{mention, picker};

/// «Riel · Órbita» with `modal` open over it and `over` drawn last, in the theme in use.
fn window(w: u16, h: u16, state: &State, open: &Picker, over: impl Fn(&mut ratatui::Frame)) -> String {
    rail(|| {
        let hud = hud_model("Observador conectado", &usage(), None, NOW);
        let mut board = Board::default();
        board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: -180, events: Some(fleet()) }), NOW);
        let panel = greeting();
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal
            .draw(|f| {
                render_board_chat(f, state, Some(&hud), board.content(), open, Some(&panel));
                over(f);
                crate::tui::theme::repaint(f.buffer_mut(), Rect::default());
            })
            .unwrap();
        html(terminal.backend().buffer())
    })
}

fn modal(w: u16, h: u16, kind: Modal, open: &Picker) -> String {
    let mut state = State::default();
    state.modal = Some(kind);
    window(w, h, &state, open, |_| {})
}

fn typed(w: u16, h: u16, input: &str, moves: usize) -> String {
    let mut state = State::default();
    state.focus = Focus::Input;
    state.set_mentions(Arc::new(
        [
            mention::Candidate::terminal("3f2a", Some("revisor"), "claude", "C:/work/voybus"),
            mention::Candidate::terminal("91bc", None, "codex", "C:/work/agent-radar"),
        ]
        .into_iter()
        .flatten()
        .collect(),
    ));
    for c in input.chars() {
        state.handle(crossterm::event::KeyEvent::from(crossterm::event::KeyCode::Char(c)));
    }
    for _ in 0..moves {
        state.handle(crossterm::event::KeyEvent::from(crossterm::event::KeyCode::Down));
    }
    window(w, h, &state, &Picker::default(), |_| {})
}

fn new_terminal(w: u16, h: u16, folders: bool) -> String {
    use crossterm::event::{KeyCode, KeyEvent};
    let program = |id: &str, label: &str| picker::Program { id: id.into(), label: label.into() };
    let folder = |path: &str, why| picker::Folder { path: path.into(), why };
    let mut launcher = picker::Launcher::new(
        vec![program("claude", "Claude Code"), program("codex", "Codex"), program("gentle-shell", "Gentle Shell"), program("opencode", "OpenCode"), program("agy", "Antigravity CLI")],
        vec![
            folder("C:/work/agent-radar", picker::SESSION_PROJECT),
            folder("C:/work/voybus", picker::RADAR_PROJECT),
            folder("C:/work/voybus-worktrees/busqueda-sin-tildes", picker::MISSION_WORKTREE),
        ],
    );
    if folders {
        launcher.key(KeyEvent::from(KeyCode::Enter));
    }
    let manage = picker::Manage::New(launcher);
    window(w, h, &State::default(), &Picker::default(), |f| {
        let area = f.area();
        picker::render(f, Rect::new(0, 0, area.width, area.height.saturating_sub(3)), &manage);
    })
}

fn engines() -> Picker {
    let cap = |engine, ready, reason| EngineCapability { engine, supported: true, ready, reason };
    let caps = [
        cap("auto", Some(true), None),
        cap("claude", Some(true), None),
        cap("openai", Some(true), None),
        cap("deepseek", Some(false), Some("Sin clave.")),
        cap("agy", None, None),
        cap("anthropic-api", Some(false), Some("Sin clave.")),
        cap("openai-api", Some(true), None),
        cap("opencode", Some(false), Some("CLI no encontrado.")),
    ];
    let mut picker = Picker::new(&caps, Some("claude"));
    picker.step(crate::tui::keys::Dir::Down);
    picker
}

fn agent(word: &str, program: &str, name: &str, project: &str, state: &str) -> choices::AgentRow {
    choices::AgentRow {
        word: word.into(), program: program.into(), name: name.into(), project: project.into(), state: state.into(),
        alive: true, hidden: state.starts_with("oculto"), hosted: word.starts_with("t-"), ..Default::default()
    }
}

fn data() -> Data {
    let talk = |id: &str, title: &str, minutes: u64, turns: usize, current: bool| choices::Conversation { id: id.into(), title: title.into(), idle_ms: minutes * 60_000, turns, current };
    Data {
        key_states: vec![("deepseek", "Disponible".into()), ("anthropic-api", "Sin clave.".into()), ("openai-api", "Disponible".into())],
        agents: vec![agent("t-3f2a", "claude", "revisor", "voybus", "trabajando"), agent("t-91bc", "codex", "", "agent-radar", "esperando permiso"), agent("t-77d0", "gentle-shell", "", "hackamine2026", "oculto · activo")],
        hidden: vec![agent("t-77d0", "gentle-shell", "", "hackamine2026", "oculto hace 3 min · sigue activo"), agent("0f8a2c1e-51aa", "opencode", "", "radar", "oculto hace 2 h")],
        missions: vec![("selecciones-chat-visual".into(), "Mejorar el aspecto de todas las selecciones".into()), ("busqueda-sin-tildes".into(), "Que la búsqueda ignore tildes".into())],
        mcp: vec![("github".into(), true), ("playwright".into(), false)],
        roots: vec!["C:/work".into()],
        watched: vec![("t-3f2a".into(), "t-3f2a (revisor · «voybus»)".into())],
        conversations: vec![
            talk("c-91ab", "Selecciones del chat más cuidadas", 4, 12, true),
            talk("c-77f0", "¿Por qué tarda tanto el primer turno con DeepSeek?", 95, 48, false),
            talk("c-5d21", "Integrar las cinco mejoras en main", 60 * 26, 131, false),
            talk("c-40aa", "Plan para la memoria semántica y la compactación automática del chat", 60 * 24 * 3, 64, false),
            talk("c-1c9e", "hola aether, como vas?", 60 * 24 * 9, 1, false),
        ],
        ..Data::default()
    }
}

fn command(line: &str, moves: usize) -> Picker {
    let items = choices::choices(line, &data()).unwrap_or_else(|| panic!("/{line} has choices"));
    let mut picker = Picker::for_choices(line, choices::title(line), items);
    for _ in 0..moves {
        picker.step(crate::tui::keys::Dir::Down);
    }
    picker
}

fn launch_of(program: &str) -> LaunchSelection {
    let catalog = crate::terminal::launch_models::for_program(program).expect("a catalogue");
    let efforts = catalog.iter().map(|c| c.efforts.clone().unwrap_or_default().into_iter().map(str::to_owned).collect()).collect();
    LaunchSelection { id: "sample".into(), program: program.into(), models: catalog.into_iter().map(|c| c.id).collect(), efforts, catalog_available: true, ..Default::default() }
}

/// A mission offered to three agents: Claude Code first, Gentle Shell with its profiles, then Codex.
fn launch_choice() -> LaunchSelection {
    let words = |list: &[&str]| list.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
    let profile = |name: &str, model: &str, thinking: &str| ProfileInfo { name: name.into(), orchestrator_model: Some(model.into()), orchestrator_thinking: Some(thinking.into()), worker_model: None, active: false };
    let claude = LaunchSelection { recommended: Some("claude-opus-5-5".into()), brief: "para interfaz".into(), star: true, ..launch_of("claude") };
    let gentle = LaunchSelection {
        id: "sample".into(),
        program: "gentle-shell".into(),
        models: words(&["antigravity/gemini-4-neon", "claude-bridge/claude-opus-5-5", "claude-bridge/claude-sonnet-5-5", "deepseek/deepseek-v4-pro"]),
        catalog_available: true,
        brief: "para código".into(),
        gentle: Some(GentleLaunchChoice {
            profiles: vec![profile("deepseek-only", "deepseek/deepseek-v4-pro", "high"), profile("opus-sonnet-deepseek", "claude-bridge/claude-opus-5-5", "medium"), profile("gemini-rapido", "antigravity/gemini-4-neon", "low")],
            providers: vec![words(&["deepseek"]), words(&["claude", "deepseek"]), words(&["agy"])],
            efforts: vec![words(&["low", "medium", "high"]); 4],
            asked: Default::default(),
            recommended: crate::assistant::actions::launch::Recommended { model: Some("claude-bridge/claude-opus-5-5".into()), effort: Some("medium".into()), profile: Some("opus-sonnet-deepseek".into()), reason: String::new() },
        }),
        ..Default::default()
    };
    let codex = launch_of("codex");
    let task = "Mejorar el aspecto de todas las selecciones del chat y de la elección de agente y modelo antes de lanzar, con un estilo coherente y cuidado.";
    let facts = LaunchFacts {
        place: "rama y carpeta propias (aether/selecciones-chat-1a2b3c) desde dc986e9a de C:/work/agent-radar; tus cambios sin commitear no entran".into(),
        also: vec!["comparte con el agente 1 imagen de este chat".into()],
        ..Default::default()
    };
    LaunchSelection { tabs: vec![claude.clone(), gentle, codex], task: task.into(), facts, ..claude }
}

/// The same choice for a task with a risk, which starts another agent too.
fn risky_launch() -> Picker {
    let mut view = launch_choice();
    view.facts.danger = vec!["envía o descarga cosas por la red".into()];
    view.facts.queued = vec![QueuedLaunch { text: "«busqueda-sin-tildes» · Claude Code con lo que elijas aquí · en work/voybus: que la búsqueda ignore tildes".into(), follows: Some("claude".into()) }];
    Picker::for_launch(view)
}

/// The launch choice with the tab moved `tabs` times and Enter pressed `enters` times.
fn launching(tabs: usize, enters: usize) -> Picker {
    let mut picker = Picker::for_launch(launch_choice());
    for _ in 0..tabs {
        picker.switch_tab(true);
    }
    for _ in 0..enters {
        assert!(picker.launch_enter().is_none());
    }
    picker
}

fn models(engine: &'static str, saved: &str, query: Option<&str>) -> Picker {
    let mut picker = engines();
    assert!(picker.open_models(engine, Some(saved)));
    picker.set_filter(query);
    picker
}

fn effort() -> Picker {
    Picker::for_efforts("claude", "Esfuerzo · claude · Opus 5.5".into(), &["low", "medium", "high", "xhigh", "max"], Some("high"), Some("xhigh")).unwrap()
}

#[test]
#[ignore = "design preview: writes an HTML page when AETHER_TUI_SELECTORS names a file"]
fn write_the_selectors_page() {
    let Some(path) = std::env::var_os("AETHER_TUI_SELECTORS") else { return };
    let (w, h) = (140, 40);
    let mut filtered = launching(0, 0);
    filtered.cycle_group(true);
    let light = |scene: &dyn Fn() -> String| {
        crate::tui::theme::preview_theme("claro");
        let page = scene();
        crate::tui::theme::preview_theme("constelación");
        page
    };
    let scenes = [
        ("/model · proveedores", modal(w, h, Modal::Provider, &engines())),
        ("/model · modelos", modal(w, h, Modal::Provider, &models("claude", "claude-opus-5-5", None))),
        ("/model · modelos de Codex", modal(w, h, Modal::Provider, &models("openai", "gpt-6.2-sol", None))),
        ("/model · modelos de DeepSeek", modal(w, h, Modal::Provider, &models("deepseek", "deepseek-v4-pro", None))),
        ("/model · buscando", modal(w, h, Modal::Provider, &models("claude", "claude-opus-5-5", Some("son")))),
        ("/effort", modal(w, h, Modal::Effort, &effort())),
        ("/resume", modal(w, h, Modal::Choice, &command("resume", 1))),
        ("/theme", modal(w, h, Modal::Choice, &command("theme", 0))),
        ("/key", modal(w, h, Modal::Choice, &command("key", 0))),
        ("/mcp", modal(w, h, Modal::Choice, &command("mcp", 1))),
        ("/stop", modal(w, h, Modal::Choice, &command("stop", 0))),
        ("/open", modal(w, h, Modal::Choice, &command("open", 2))),
        ("/unhide", modal(w, h, Modal::Choice, &command("unhide", 0))),
        ("/voz", modal(w, h, Modal::Choice, &command("voz", 0))),
        ("/computer", modal(w, h, Modal::Choice, &command("computer", 0))),
        ("/computer motor", modal(w, h, Modal::Choice, &command("computer motor", 0))),
        ("/mission", modal(w, h, Modal::Choice, &command("mission", 0))),
        ("/merge", modal(w, h, Modal::Choice, &command("merge", 0))),
        ("/budget", modal(w, h, Modal::Choice, &command("budget", 1))),
        ("lanzar · Claude Code", modal(w, h, Modal::Provider, &launching(0, 0))),
        ("lanzar · familia filtrada", modal(w, h, Modal::Provider, &filtered)),
        ("lanzar · esfuerzo", modal(w, h, Modal::Provider, &launching(0, 1))),
        ("lanzar · Gentle Shell · perfil", modal(w, h, Modal::Provider, &launching(1, 0))),
        ("lanzar · Gentle Shell · modelo", modal(w, h, Modal::Provider, &launching(1, 1))),
        ("lanzar · Gentle Shell · esfuerzo", modal(w, h, Modal::Provider, &launching(1, 2))),
        ("lanzar · Codex", modal(w, h, Modal::Provider, &launching(2, 0))),
        ("lanzar · con riesgo y otro agente", modal(w, h, Modal::Provider, &risky_launch())),
        ("n · programa", new_terminal(w, h, false)),
        ("n · carpeta", new_terminal(w, h, true)),
        ("sugerencias /", typed(w, h, "/", 2)),
        ("sugerencias /theme", typed(w, h, "/theme ", 1)),
        ("menciones @", typed(w, h, "@", 0)),
        ("80×24 · /model · proveedores", modal(80, 24, Modal::Provider, &engines())),
        ("80×24 · /model · modelos", modal(80, 24, Modal::Provider, &models("claude", "claude-opus-5-5", None))),
        ("80×24 · /open", modal(80, 24, Modal::Choice, &command("open", 2))),
        ("80×24 · /unhide", modal(80, 24, Modal::Choice, &command("unhide", 0))),
        ("80×24 · /resume", modal(80, 24, Modal::Choice, &command("resume", 1))),
        ("80×24 · lanzar", modal(80, 24, Modal::Provider, &launching(0, 0))),
        ("80×24 · lanzar · perfil", modal(80, 24, Modal::Provider, &launching(1, 0))),
        ("48×16 · lanzar", modal(48, 16, Modal::Provider, &launching(0, 0))),
        ("claro · lanzar", light(&|| modal(w, h, Modal::Provider, &launching(0, 0)))),
        ("claro · lanzar · Gentle Shell", light(&|| modal(w, h, Modal::Provider, &launching(1, 0)))),
        ("claro · /model · proveedores", light(&|| modal(w, h, Modal::Provider, &engines()))),
        ("claro · /resume", light(&|| modal(w, h, Modal::Choice, &command("resume", 1)))),
    ];
    std::fs::write(path, page(&scenes.map(|(title, body)| (title.to_owned(), body)))).unwrap();
}
